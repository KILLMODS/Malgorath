use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};
use crate::value::{SendValue, Value};
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Общий реестр каналов, мьютексов и активных потоков ОС.
#[derive(Clone)]
pub struct ThreadSharedState {
    next_id: Arc<Mutex<u64>>,
    senders: Arc<Mutex<HashMap<u64, Arc<Mutex<mpsc::Sender<SendValue>>>>>>,
    receivers: Arc<Mutex<HashMap<u64, Arc<Mutex<mpsc::Receiver<SendValue>>>>>>,
    mutexes: Arc<Mutex<HashMap<u64, Arc<Mutex<SendValue>>>>>,
}

impl Default for ThreadSharedState {
    fn default() -> Self {
        Self::new()
    }
}

impl ThreadSharedState {
    pub fn new() -> Self {
        Self {
            next_id: Arc::new(Mutex::new(1)),
            senders: Arc::new(Mutex::new(HashMap::new())),
            receivers: Arc::new(Mutex::new(HashMap::new())),
            mutexes: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn alloc_id(&self) -> u64 {
        let mut guard = self.next_id.lock().unwrap_or_else(|e| e.into_inner());
        let id = *guard;
        *guard = id.saturating_add(1);
        id
    }

    pub fn create_channel(&self) -> u64 {
        let id = self.alloc_id();
        let (tx, rx) = mpsc::channel();
        self.senders
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, Arc::new(Mutex::new(tx)));
        self.receivers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, Arc::new(Mutex::new(rx)));
        id
    }

    pub fn send(&self, chan_id: u64, val: SendValue, span: Span) -> MlgResult<()> {
        let tx_arc = {
            let map = self.senders.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&chan_id).cloned()
        };
        let Some(tx_arc) = tx_arc else {
            return Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Канал #{} не найден или закрыт", chan_id),
                span,
            ));
        };
        let guard = tx_arc.lock().unwrap_or_else(|e| e.into_inner());
        guard.send(val).map_err(|_| {
            Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Получатель канала #{} уже закрыт", chan_id),
                span,
            )
        })
    }

    pub fn recv(&self, chan_id: u64, span: Span) -> MlgResult<SendValue> {
        let rx_arc = {
            let map = self.receivers.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&chan_id).cloned()
        };
        let Some(rx_arc) = rx_arc else {
            return Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Канал #{} не найден", chan_id),
                span,
            ));
        };
        let guard = rx_arc.lock().unwrap_or_else(|e| e.into_inner());
        guard.recv().map_err(|_| {
            Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Канал #{} закрыт отправителем", chan_id),
                span,
            )
        })
    }

    pub fn recv_timeout(&self, chan_id: u64, ms: u64, span: Span) -> MlgResult<Option<SendValue>> {
        let rx_arc = {
            let map = self.receivers.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&chan_id).cloned()
        };
        let Some(rx_arc) = rx_arc else {
            return Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Канал #{} не найден", chan_id),
                span,
            ));
        };
        let guard = rx_arc.lock().unwrap_or_else(|e| e.into_inner());
        match guard.recv_timeout(Duration::from_millis(ms)) {
            Ok(v) => Ok(Some(v)),
            Err(_) => Ok(None),
        }
    }

    pub fn try_recv(&self, chan_id: u64, span: Span) -> MlgResult<Option<SendValue>> {
        let rx_arc = {
            let map = self.receivers.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&chan_id).cloned()
        };
        let Some(rx_arc) = rx_arc else {
            return Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Канал #{} не найден", chan_id),
                span,
            ));
        };
        let guard = rx_arc.lock().unwrap_or_else(|e| e.into_inner());
        match guard.try_recv() {
            Ok(v) => Ok(Some(v)),
            Err(mpsc::TryRecvError::Empty) | Err(mpsc::TryRecvError::Disconnected) => Ok(None),
        }
    }

    pub fn create_mutex(&self, initial: SendValue) -> u64 {
        let id = self.alloc_id();
        self.mutexes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, Arc::new(Mutex::new(initial)));
        id
    }

    pub fn mutex_get(&self, id: u64, span: Span) -> MlgResult<SendValue> {
        let map = self.mutexes.lock().unwrap_or_else(|e| e.into_inner());
        let Some(m) = map.get(&id).cloned() else {
            return Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Мьютекс #{} не найден", id),
                span,
            ));
        };
        drop(map);
        let guard = m.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.clone())
    }

    pub fn mutex_set(&self, id: u64, val: SendValue, span: Span) -> MlgResult<()> {
        let map = self.mutexes.lock().unwrap_or_else(|e| e.into_inner());
        let Some(m) = map.get(&id).cloned() else {
            return Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Мьютекс #{} не найден", id),
                span,
            ));
        };
        drop(map);
        let mut guard = m.lock().unwrap_or_else(|e| e.into_inner());
        *guard = val;
        Ok(())
    }
}

/// Локальный для ВМ реестр запущенных потоков и разделяемого состояния.
pub struct ThreadRegistry {
    next_thread_id: u64,
    threads: HashMap<u64, JoinHandle<Result<SendValue, Diagnostic>>>,
    pub shared: ThreadSharedState,
}

impl Default for ThreadRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ThreadRegistry {
    pub fn new() -> Self {
        Self {
            next_thread_id: 1,
            threads: HashMap::new(),
            shared: ThreadSharedState::new(),
        }
    }

    pub fn with_shared(shared: ThreadSharedState) -> Self {
        Self {
            next_thread_id: 1,
            threads: HashMap::new(),
            shared,
        }
    }

    pub fn register_thread(&mut self, handle: JoinHandle<Result<SendValue, Diagnostic>>) -> u64 {
        let id = self.next_thread_id;
        self.next_thread_id = self.next_thread_id.saturating_add(1);
        self.threads.insert(id, handle);
        id
    }

    pub fn join_thread(&mut self, id: u64, span: Span) -> MlgResult<Value> {
        let Some(handle) = self.threads.remove(&id) else {
            return Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Поток #{} не найден или уже завершён", id),
                span,
            ));
        };
        match handle.join() {
            Ok(Ok(sv)) => Ok(Value::from_send_value(sv)),
            Ok(Err(diag)) => Err(diag),
            Err(_) => Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Поток #{} аварийно завершился (panic)", id),
                span,
            )),
        }
    }

    pub fn is_finished(&self, id: u64) -> bool {
        self.threads
            .get(&id)
            .map(|h| h.is_finished())
            .unwrap_or(true)
    }

    pub fn join_all(&mut self, span: Span) -> MlgResult<usize> {
        let ids: Vec<u64> = self.threads.keys().copied().collect();
        let count = ids.len();
        for id in ids {
            let _ = self.join_thread(id, span)?;
        }
        Ok(count)
    }
}

/// Диспетчер не-VM методов модуля `Thread. ...` (`spawn`, `join`, `await` поддерживаются ВМ).
pub fn call_thread_basic(
    reg: &mut ThreadRegistry,
    method: &str,
    args: Vec<Value>,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "sleep_ms" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Thread.sleep_ms ожидает 1 аргумент (миллисекунды)",
                    span,
                ));
            }
            let ms = args[0].as_i64(span)?;
            if ms > 0 {
                std::thread::sleep(Duration::from_millis(ms as u64));
            }
            Ok(Value::Void)
        }
        "sleep" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Thread.sleep ожидает 1 аргумент (секунды: double)",
                    span,
                ));
            }
            let secs = args[0].as_f64(span)?;
            if secs.is_finite() && secs > 0.0 {
                std::thread::sleep(Duration::from_secs_f64(secs));
            }
            Ok(Value::Void)
        }
        "yield_now" => {
            std::thread::yield_now();
            Ok(Value::Void)
        }
        "channel" => {
            if !args.is_empty() {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Thread.channel не принимает аргументов",
                    span,
                ));
            }
            Ok(Value::ChannelHandle(reg.shared.create_channel()))
        }
        "send" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Thread.send ожидает 2 аргумента (channel, value)",
                    span,
                ));
            }
            let cid = match &args[0] {
                Value::ChannelHandle(id) => *id,
                other => other.as_u64(span)?,
            };
            let sv = args[1].to_send_value(span)?;
            reg.shared.send(cid, sv, span)?;
            Ok(Value::Void)
        }
        "recv" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Thread.recv ожидает 1 аргумент (channel)",
                    span,
                ));
            }
            let cid = match &args[0] {
                Value::ChannelHandle(id) => *id,
                other => other.as_u64(span)?,
            };
            let sv = reg.shared.recv(cid, span)?;
            Ok(Value::from_send_value(sv))
        }
        "recv_timeout" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Thread.recv_timeout ожидает 2 аргумента (channel, timeout_ms)",
                    span,
                ));
            }
            let cid = match &args[0] {
                Value::ChannelHandle(id) => *id,
                other => other.as_u64(span)?,
            };
            let ms = args[1].as_i64(span)?.max(0) as u64;
            let opt = reg.shared.recv_timeout(cid, ms, span)?;
            Ok(Value::OptionVal(
                opt.map(|sv| Box::new(Value::from_send_value(sv))),
            ))
        }
        "try_recv" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Thread.try_recv ожидает 1 аргумент (channel)",
                    span,
                ));
            }
            let cid = match &args[0] {
                Value::ChannelHandle(id) => *id,
                other => other.as_u64(span)?,
            };
            let opt = reg.shared.try_recv(cid, span)?;
            Ok(Value::OptionVal(
                opt.map(|sv| Box::new(Value::from_send_value(sv))),
            ))
        }
        "mutex_new" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Thread.mutex_new ожидает 1 аргумент (начальное значение)",
                    span,
                ));
            }
            let sv = args[0].to_send_value(span)?;
            Ok(Value::MutexHandle(reg.shared.create_mutex(sv)))
        }
        "mutex_get" | "mutex_lock" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Thread.mutex_get ожидает 1 аргумент (mutex)",
                    span,
                ));
            }
            let mid = match &args[0] {
                Value::MutexHandle(id) => *id,
                other => other.as_u64(span)?,
            };
            let sv = reg.shared.mutex_get(mid, span)?;
            Ok(Value::from_send_value(sv))
        }
        "mutex_set" | "mutex_unlock" => {
            if args.len() != 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Thread.mutex_set ожидает 2 аргумента (mutex, new_value)",
                    span,
                ));
            }
            let mid = match &args[0] {
                Value::MutexHandle(id) => *id,
                other => other.as_u64(span)?,
            };
            let sv = args[1].to_send_value(span)?;
            reg.shared.mutex_set(mid, sv, span)?;
            Ok(Value::Void)
        }
        "available_parallelism" | "cpu_count" => {
            let count = std::thread::available_parallelism()
                .map(|n| n.get() as i64)
                .unwrap_or(1);
            Ok(Value::Int(count))
        }
        "is_finished" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Thread.is_finished ожидает 1 аргумент (thread_handle)",
                    span,
                ));
            }
            let tid = match &args[0] {
                Value::ThreadHandle(id) | Value::TaskHandle(id) => *id,
                other => other.as_u64(span)?,
            };
            Ok(Value::Bool(reg.is_finished(tid)))
        }
        "join" | "await" => {
            if args.len() != 1 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Thread.join ожидает 1 аргумент (thread_handle)",
                    span,
                ));
            }
            let tid = match &args[0] {
                Value::ThreadHandle(id) | Value::TaskHandle(id) => *id,
                other => other.as_u64(span)?,
            };
            reg.join_thread(tid, span)
        }
        "join_all" => {
            let n = reg.join_all(span)?;
            Ok(Value::Int(n as i64))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Thread.{}'", method),
            span,
        )),
    }
}
