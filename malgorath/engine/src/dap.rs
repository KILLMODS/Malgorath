use crate::bytecode::compile_to_bytecode;
use crate::lexer;
use crate::parser::Parser;
use crate::typecheck;
use crate::vm::{
    execute_bytecode_with_debug, DebugAction, DebugFrameSnapshot, DebugHook, VmConfig,
};
use malgorath_win32::TargetArch;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};

pub enum StepMode {
    Continue,
    StepIn,
    StepOver { target_depth: usize },
    StepOut { target_depth: usize },
    Stop,
}

pub enum DapCommand {
    StepMode(StepMode),
    UpdateBreakpoints(HashSet<usize>),
}

#[derive(Default)]
pub struct SharedDebugState {
    pub frames: Vec<DebugFrameSnapshot>,
}

struct DapVmHook {
    program_path: String,
    source_path: String,
    breakpoints: Arc<Mutex<HashMap<String, HashSet<usize>>>>,
    shared_state: Arc<Mutex<SharedDebugState>>,
    cmd_rx: mpsc::Receiver<DapCommand>,
    out_tx: mpsc::Sender<Value>,
    mode: StepMode,
}

impl DapVmHook {
    fn emit_event(&self, event: &str, body: Value) {
        let _ = self.out_tx.send(json!({
            "type": "event",
            "event": event,
            "body": body,
        }));
    }

    fn drain_nonblocking_updates(&mut self) {
        while let Ok(cmd) = self.cmd_rx.try_recv() {
            if let DapCommand::UpdateBreakpoints(bps) = cmd {
                if let Ok(mut map) = self.breakpoints.lock() {
                    map.insert(self.source_path.clone(), bps);
                }
            }
        }
    }

    fn has_breakpoint(&self, line: usize) -> bool {
        if let Ok(map) = self.breakpoints.lock() {
            if let Some(lines) = map.get(&self.program_path) {
                if lines.contains(&line) {
                    return true;
                }
            }
            for lines in map.values() {
                if lines.contains(&line) {
                    return true;
                }
            }
        }
        false
    }
}

impl DebugHook for DapVmHook {
    fn on_step(
        &mut self,
        line: usize,
        call_depth: usize,
        frames: &[DebugFrameSnapshot],
    ) -> DebugAction {
        self.drain_nonblocking_updates();

        let hit_bp = self.has_breakpoint(line);
        let should_stop = match self.mode {
            StepMode::Stop => return DebugAction::Stop,
            StepMode::Continue => hit_bp,
            StepMode::StepIn => true,
            StepMode::StepOver { target_depth } => hit_bp || call_depth <= target_depth,
            StepMode::StepOut { target_depth } => hit_bp || call_depth < target_depth,
        };

        if !should_stop {
            return DebugAction::Continue;
        }

        if let Ok(mut st) = self.shared_state.lock() {
            st.frames = frames.to_vec();
        }

        let reason = if hit_bp { "breakpoint" } else { "step" };
        self.emit_event(
            "stopped",
            json!({
                "reason": reason,
                "threadId": 1,
                "allThreadsStopped": true
            }),
        );

        loop {
            match self.cmd_rx.recv() {
                Ok(DapCommand::UpdateBreakpoints(bps)) => {
                    if let Ok(mut map) = self.breakpoints.lock() {
                        map.insert(self.source_path.clone(), bps);
                    }
                }
                Ok(DapCommand::StepMode(new_mode)) => {
                    self.mode = new_mode;
                    return match self.mode {
                        StepMode::Continue => DebugAction::Continue,
                        StepMode::StepIn => DebugAction::StepIn,
                        StepMode::StepOver { .. } => DebugAction::StepOver,
                        StepMode::StepOut { .. } => DebugAction::StepOut,
                        StepMode::Stop => DebugAction::Stop,
                    };
                }
                Err(_) => return DebugAction::Stop,
            }
        }
    }

    fn on_output(&mut self, text: &str, is_stderr: bool) {
        self.emit_event(
            "output",
            json!({
                "category": if is_stderr { "stderr" } else { "stdout" },
                "output": text
            }),
        );
    }
}

/// Запускает сервер Debug Adapter Protocol (DAP) по протоколу stdio (`malgo-raf --dap`).
pub fn run_dap_server() {
    let stdin = io::stdin();
    let stdout = Arc::new(Mutex::new(io::stdout()));
    let mut reader = BufReader::new(stdin.lock());

    let (evt_tx, evt_rx) = mpsc::channel::<Value>();
    let seq = Arc::new(AtomicU64::new(1));

    let writer_out = Arc::clone(&stdout);
    let writer_seq = Arc::clone(&seq);
    let writer_handle = std::thread::Builder::new()
        .name("malgorath-dap-writer".to_string())
        .spawn(move || {
            while let Ok(mut evt) = evt_rx.recv() {
                if let Some(obj) = evt.as_object_mut() {
                    let s = writer_seq.fetch_add(1, Ordering::SeqCst);
                    obj.insert("seq".to_string(), json!(s));
                }
                if let Ok(mut out) = writer_out.lock() {
                    if write_dap_message(&mut *out, &evt).is_err() {
                        break;
                    }
                }
            }
        })
        .ok();

    let breakpoints: Arc<Mutex<HashMap<String, HashSet<usize>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let shared_state: Arc<Mutex<SharedDebugState>> =
        Arc::new(Mutex::new(SharedDebugState::default()));

    let mut cmd_tx: Option<mpsc::Sender<DapCommand>> = None;
    let mut launch_program: Option<String> = None;
    let mut launch_args: Vec<String> = Vec::new();
    let mut stop_on_entry = false;

    while let Ok(Some(msg)) = read_dap_message(&mut reader) {
        let req_seq = msg.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
        let command = msg.get("command").and_then(|v| v.as_str()).unwrap_or("");
        let arguments = msg.get("arguments").cloned().unwrap_or(Value::Null);

        let mut local_seq = seq.load(Ordering::SeqCst);
        let response = handle_dap_command(
            command,
            &arguments,
            req_seq,
            &mut local_seq,
            &breakpoints,
            &shared_state,
            &mut cmd_tx,
            &evt_tx,
            &mut launch_program,
            &mut launch_args,
            &mut stop_on_entry,
        );
        // Синхронизируем счётчик последовательностей после формирования ответа
        let mut reply = response.reply;
        if let Some(obj) = reply.as_object_mut() {
            let s = seq.fetch_add(1, Ordering::SeqCst);
            obj.insert("seq".to_string(), json!(s));
        }

        if let Ok(mut out) = stdout.lock() {
            let _ = write_dap_message(&mut *out, &reply);
        }
        for evt in response.extra_events {
            let _ = evt_tx.send(evt);
        }

        if command == "disconnect" || command == "terminate" {
            break;
        }
    }

    drop(evt_tx);
    if let Some(h) = writer_handle {
        let _ = h.join();
    }
}

pub struct DapResponseBundle {
    pub reply: Value,
    pub extra_events: Vec<Value>,
}

/// Обрабатывает одиночный DAP-запрос (используется как сервером stdio, так и автотестами).
#[allow(clippy::too_many_arguments)]
pub fn handle_dap_command(
    command: &str,
    arguments: &Value,
    req_seq: u64,
    seq: &mut u64,
    breakpoints: &Arc<Mutex<HashMap<String, HashSet<usize>>>>,
    shared_state: &Arc<Mutex<SharedDebugState>>,
    cmd_tx: &mut Option<mpsc::Sender<DapCommand>>,
    evt_tx: &mpsc::Sender<Value>,
    launch_program: &mut Option<String>,
    launch_args: &mut Vec<String>,
    stop_on_entry: &mut bool,
) -> DapResponseBundle {
    let mut next_seq = || {
        let s = *seq;
        *seq += 1;
        s
    };

    match command {
        "initialize" => DapResponseBundle {
            reply: json!({
                "seq": next_seq(),
                "type": "response",
                "request_seq": req_seq,
                "success": true,
                "command": "initialize",
                "body": {
                    "supportsConfigurationDoneRequest": true,
                    "supportsEvaluateForHovers": true,
                    "supportsTerminateRequest": true
                }
            }),
            extra_events: vec![json!({
                "type": "event",
                "event": "initialized",
                "body": {}
            })],
        },
        "launch" => {
            if let Some(cwd) = arguments.get("cwd").and_then(|v| v.as_str()) {
                let p = PathBuf::from(cwd);
                if p.is_dir() {
                    let _ = std::env::set_current_dir(&p);
                }
            }
            let prog = arguments
                .get("program")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            *launch_program = prog;
            *stop_on_entry = arguments
                .get("stopOnEntry")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            *launch_args = arguments
                .get("args")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();

            DapResponseBundle {
                reply: json!({
                    "seq": next_seq(),
                    "type": "response",
                    "request_seq": req_seq,
                    "success": true,
                    "command": "launch"
                }),
                extra_events: Vec::new(),
            }
        }
        "setBreakpoints" => {
            let src_path = arguments
                .pointer("/source/path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let mut lines = HashSet::new();
            let mut verified = Vec::new();
            if let Some(arr) = arguments.get("breakpoints").and_then(|v| v.as_array()) {
                for bp in arr {
                    if let Some(line) = bp.get("line").and_then(|v| v.as_u64()) {
                        let ln = line as usize;
                        lines.insert(ln);
                        verified.push(json!({ "verified": true, "line": ln }));
                    }
                }
            }
            if let Ok(mut map) = breakpoints.lock() {
                map.insert(src_path, lines.clone());
            }
            if let Some(tx) = cmd_tx {
                let _ = tx.send(DapCommand::UpdateBreakpoints(lines));
            }
            DapResponseBundle {
                reply: json!({
                    "seq": next_seq(),
                    "type": "response",
                    "request_seq": req_seq,
                    "success": true,
                    "command": "setBreakpoints",
                    "body": { "breakpoints": verified }
                }),
                extra_events: Vec::new(),
            }
        }
        "configurationDone" => {
            if let Some(path) = launch_program.clone() {
                let (tx, rx) = mpsc::channel::<DapCommand>();
                *cmd_tx = Some(tx);
                let bps = Arc::clone(breakpoints);
                let st = Arc::clone(shared_state);
                let etx = evt_tx.clone();
                let args = launch_args.clone();
                let entry_stop = *stop_on_entry;

                std::thread::Builder::new()
                    .name("malgorath-dap-vm".to_string())
                    .stack_size(32 * 1024 * 1024)
                    .spawn(move || {
                        let res =
                            launch_debug_program(&path, args, entry_stop, bps, st, rx, etx.clone());
                        let code = match res {
                            Ok(c) => c,
                            Err(err_msg) => {
                                let _ = etx.send(json!({
                                    "type": "event",
                                    "event": "output",
                                    "body": {
                                        "category": "stderr",
                                        "output": format!("{}\n", err_msg)
                                    }
                                }));
                                1
                            }
                        };
                        let _ = etx.send(json!({
                            "type": "event",
                            "event": "exited",
                            "body": { "exitCode": code }
                        }));
                        let _ = etx.send(json!({
                            "type": "event",
                            "event": "terminated",
                            "body": {}
                        }));
                    })
                    .ok();
            }
            DapResponseBundle {
                reply: json!({
                    "seq": next_seq(),
                    "type": "response",
                    "request_seq": req_seq,
                    "success": true,
                    "command": "configurationDone"
                }),
                extra_events: Vec::new(),
            }
        }
        "threads" => DapResponseBundle {
            reply: json!({
                "seq": next_seq(),
                "type": "response",
                "request_seq": req_seq,
                "success": true,
                "command": "threads",
                "body": {
                    "threads": [{ "id": 1, "name": "Главный поток Malgorath VM" }]
                }
            }),
            extra_events: Vec::new(),
        },
        "stackTrace" => {
            let src_path = launch_program.clone().unwrap_or_default();
            let frames = shared_state
                .lock()
                .map(|st| {
                    st.frames
                        .iter()
                        .map(|f| {
                            json!({
                                "id": f.id + 1,
                                "name": f.name,
                                "line": f.line,
                                "column": 1,
                                "source": { "path": src_path }
                            })
                        })
                        .collect::<Vec<Value>>()
                })
                .unwrap_or_default();
            let total = frames.len();
            DapResponseBundle {
                reply: json!({
                    "seq": next_seq(),
                    "type": "response",
                    "request_seq": req_seq,
                    "success": true,
                    "command": "stackTrace",
                    "body": {
                        "stackFrames": frames,
                        "totalFrames": total
                    }
                }),
                extra_events: Vec::new(),
            }
        }
        "scopes" => {
            let frame_id = arguments
                .get("frameId")
                .and_then(|v| v.as_u64())
                .unwrap_or(1);
            DapResponseBundle {
                reply: json!({
                    "seq": next_seq(),
                    "type": "response",
                    "request_seq": req_seq,
                    "success": true,
                    "command": "scopes",
                    "body": {
                        "scopes": [{
                            "name": "Локальные переменные",
                            "variablesReference": frame_id,
                            "expensive": false
                        }]
                    }
                }),
                extra_events: Vec::new(),
            }
        }
        "variables" => {
            let vref = arguments
                .get("variablesReference")
                .and_then(|v| v.as_u64())
                .unwrap_or(1) as usize;
            let frame_idx = vref.saturating_sub(1);
            let vars = shared_state
                .lock()
                .map(|st| {
                    st.frames
                        .iter()
                        .find(|f| f.id == frame_idx)
                        .map(|f| {
                            f.locals
                                .iter()
                                .map(|v| {
                                    json!({
                                        "name": v.name,
                                        "value": v.value,
                                        "type": v.ty,
                                        "variablesReference": 0
                                    })
                                })
                                .collect::<Vec<Value>>()
                        })
                        .unwrap_or_default()
                })
                .unwrap_or_default();
            DapResponseBundle {
                reply: json!({
                    "seq": next_seq(),
                    "type": "response",
                    "request_seq": req_seq,
                    "success": true,
                    "command": "variables",
                    "body": { "variables": vars }
                }),
                extra_events: Vec::new(),
            }
        }
        "evaluate" => {
            let expr = arguments
                .get("expression")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let frame_idx = arguments
                .get("frameId")
                .and_then(|v| v.as_u64())
                .map(|id| id.saturating_sub(1) as usize);
            let result_str = shared_state
                .lock()
                .ok()
                .and_then(|st| {
                    let frame = frame_idx
                        .and_then(|fid| st.frames.iter().find(|f| f.id == fid))
                        .or_else(|| st.frames.first())?;
                    frame
                        .locals
                        .iter()
                        .find(|v| v.name == expr)
                        .map(|v| (v.value.clone(), v.ty.clone()))
                })
                .unwrap_or_else(|| {
                    (
                        format!("Выражение '{}' не найдено в текущем кадре", expr),
                        "string".to_string(),
                    )
                });
            DapResponseBundle {
                reply: json!({
                    "seq": next_seq(),
                    "type": "response",
                    "request_seq": req_seq,
                    "success": true,
                    "command": "evaluate",
                    "body": {
                        "result": result_str.0,
                        "type": result_str.1,
                        "variablesReference": 0
                    }
                }),
                extra_events: Vec::new(),
            }
        }
        "continue" => {
            if let Some(tx) = cmd_tx {
                let _ = tx.send(DapCommand::StepMode(StepMode::Continue));
            }
            DapResponseBundle {
                reply: json!({
                    "seq": next_seq(),
                    "type": "response",
                    "request_seq": req_seq,
                    "success": true,
                    "command": "continue",
                    "body": { "allThreadsContinued": true }
                }),
                extra_events: Vec::new(),
            }
        }
        "next" => {
            let depth = shared_state.lock().map(|st| st.frames.len()).unwrap_or(1);
            if let Some(tx) = cmd_tx {
                let _ = tx.send(DapCommand::StepMode(StepMode::StepOver {
                    target_depth: depth,
                }));
            }
            DapResponseBundle {
                reply: json!({
                    "seq": next_seq(),
                    "type": "response",
                    "request_seq": req_seq,
                    "success": true,
                    "command": "next"
                }),
                extra_events: Vec::new(),
            }
        }
        "stepIn" => {
            if let Some(tx) = cmd_tx {
                let _ = tx.send(DapCommand::StepMode(StepMode::StepIn));
            }
            DapResponseBundle {
                reply: json!({
                    "seq": next_seq(),
                    "type": "response",
                    "request_seq": req_seq,
                    "success": true,
                    "command": "stepIn"
                }),
                extra_events: Vec::new(),
            }
        }
        "stepOut" => {
            let depth = shared_state.lock().map(|st| st.frames.len()).unwrap_or(1);
            if let Some(tx) = cmd_tx {
                let _ = tx.send(DapCommand::StepMode(StepMode::StepOut {
                    target_depth: depth,
                }));
            }
            DapResponseBundle {
                reply: json!({
                    "seq": next_seq(),
                    "type": "response",
                    "request_seq": req_seq,
                    "success": true,
                    "command": "stepOut"
                }),
                extra_events: Vec::new(),
            }
        }
        "disconnect" | "terminate" => {
            if let Some(tx) = cmd_tx {
                let _ = tx.send(DapCommand::StepMode(StepMode::Stop));
            }
            DapResponseBundle {
                reply: json!({
                    "seq": next_seq(),
                    "type": "response",
                    "request_seq": req_seq,
                    "success": true,
                    "command": command
                }),
                extra_events: Vec::new(),
            }
        }
        _ => DapResponseBundle {
            reply: json!({
                "seq": next_seq(),
                "type": "response",
                "request_seq": req_seq,
                "success": true,
                "command": command
            }),
            extra_events: Vec::new(),
        },
    }
}

fn launch_debug_program(
    path: &str,
    cli_args: Vec<String>,
    stop_on_entry: bool,
    breakpoints: Arc<Mutex<HashMap<String, HashSet<usize>>>>,
    shared_state: Arc<Mutex<SharedDebugState>>,
    cmd_rx: mpsc::Receiver<DapCommand>,
    out_tx: mpsc::Sender<Value>,
) -> Result<i32, String> {
    let source = fs::read_to_string(path)
        .map_err(|e| format!("Не удалось открыть файл '{}' для отладки: {}", path, e))?;
    let tokens = lexer::tokenize(&source).map_err(|d| d.format_with_source(&source))?;
    let mut parser = Parser::new(tokens);
    let program = parser
        .parse_program()
        .map_err(|d| d.format_with_source(&source))?;
    let report = typecheck::check_program(&program);
    if report.has_errors() {
        let msgs: Vec<String> = report
            .diagnostics
            .iter()
            .filter(|d| d.severity == malgorath_stdlib::error::Severity::Error)
            .map(|d| d.format_with_source(&source))
            .collect();
        return Err(msgs.join("\n"));
    }

    let module = compile_to_bytecode(&program, report.total_cost);
    let mut hook = DapVmHook {
        program_path: path.to_string(),
        source_path: path.to_string(),
        breakpoints,
        shared_state,
        cmd_rx,
        out_tx,
        mode: if stop_on_entry {
            StepMode::StepIn
        } else {
            StepMode::Continue
        },
    };
    let config = VmConfig {
        cli_args,
        target_arch: TargetArch::Auto,
        capture_output: false,
        ..VmConfig::default()
    };
    let res = execute_bytecode_with_debug(&module, config, &mut hook)
        .map_err(|d| d.format_with_source(&source))?;
    Ok(res.exit_code)
}

fn read_dap_message<R: BufRead>(reader: &mut R) -> io::Result<Option<Value>> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
            if let Ok(len) = rest.trim().parse::<usize>() {
                content_length = Some(len);
            }
        }
    }
    let Some(len) = content_length else {
        return Ok(None);
    };
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    let val: Value =
        serde_json::from_slice(&buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Some(val))
}

fn write_dap_message<W: Write>(writer: &mut W, msg: &Value) -> io::Result<()> {
    let body = serde_json::to_string(msg)?;
    write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::Duration;

    #[test]
    fn test_dap_launch_and_output_e2e() {
        let example = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("examples")
            .join("01_hello.mlg");
        let prog_path = example.to_string_lossy().to_string();

        let (evt_tx, evt_rx) = mpsc::channel::<Value>();
        let breakpoints = Arc::new(Mutex::new(HashMap::new()));
        let shared_state = Arc::new(Mutex::new(SharedDebugState::default()));
        let mut seq = 1u64;
        let mut cmd_tx = None;
        let mut launch_program = None;
        let mut launch_args = Vec::new();
        let mut stop_on_entry = false;

        let init = handle_dap_command(
            "initialize",
            &json!({}),
            1,
            &mut seq,
            &breakpoints,
            &shared_state,
            &mut cmd_tx,
            &evt_tx,
            &mut launch_program,
            &mut launch_args,
            &mut stop_on_entry,
        );
        assert_eq!(init.reply["success"], json!(true));
        assert_eq!(init.extra_events.len(), 1);

        let launch = handle_dap_command(
            "launch",
            &json!({ "program": prog_path, "stopOnEntry": false }),
            2,
            &mut seq,
            &breakpoints,
            &shared_state,
            &mut cmd_tx,
            &evt_tx,
            &mut launch_program,
            &mut launch_args,
            &mut stop_on_entry,
        );
        assert_eq!(launch.reply["success"], json!(true));

        let conf = handle_dap_command(
            "configurationDone",
            &json!({}),
            3,
            &mut seq,
            &breakpoints,
            &shared_state,
            &mut cmd_tx,
            &evt_tx,
            &mut launch_program,
            &mut launch_args,
            &mut stop_on_entry,
        );
        assert_eq!(conf.reply["success"], json!(true));

        let mut saw_output = false;
        let mut saw_exited = false;
        let mut saw_terminated = false;
        for _ in 0..30 {
            match evt_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(ev) => match ev.get("event").and_then(|v| v.as_str()) {
                    Some("output") => saw_output = true,
                    Some("exited") => {
                        assert_eq!(ev["body"]["exitCode"], json!(0));
                        saw_exited = true;
                    }
                    Some("terminated") => {
                        saw_terminated = true;
                        break;
                    }
                    _ => {}
                },
                Err(_) => break,
            }
        }
        assert!(saw_output, "DAP не прислал событие output от VM");
        assert!(saw_exited, "DAP не прислал событие exited");
        assert!(saw_terminated, "DAP не прислал событие terminated");
    }
}
