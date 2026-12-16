use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Порог длительности сна (в секундах), после которого ВМ выдаёт предупреждение W001.
pub const LONG_SLEEP_WARN_SECS: f64 = 60.0;

#[derive(Default)]
pub struct TimeState {
    next_sw_id: i64,
    last_sw_id: Option<i64>,
    stopwatches: HashMap<i64, StopwatchEntry>,
}

struct StopwatchEntry {
    start: Instant,
    elapsed_secs: Option<f64>,
}

impl TimeState {
    pub fn new() -> Self {
        Self {
            next_sw_id: 1,
            last_sw_id: None,
            stopwatches: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DateTimeParts {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub weekday_sun0: u32,
    pub tz_offset_minutes: i32,
}

fn expect_args(args: &[Value], min: usize, max: usize, name: &str, span: Span) -> MlgResult<()> {
    if args.len() < min || args.len() > max {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!(
                "Time.{} ожидает от {} до {} аргумент(ов), получено {}",
                name,
                min,
                max,
                args.len()
            ),
            span,
        ));
    }
    Ok(())
}

fn require_win_binding(has_win: bool, method: &str, span: Span) -> MlgResult<()> {
    if !has_win {
        return Err(Diagnostic::error_with_details(
            "E016",
            ErrorKind::ClearanceError,
            format!(
                "Для Time.{} нужно подключить вместе библиотеки Time и Win",
                method
            ),
            "Укажите в прологе: vault<..., Time@1.0, Win@1.0>::bind;",
            span,
        ));
    }
    Ok(())
}

pub fn check_sleep_duration(secs: f64, span: Span) -> MlgResult<Option<String>> {
    if !secs.is_finite() || secs < 0.0 {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            format!(
                "Длительность сна Time.sleep должна быть неотрицательным конечным числом, получено {}",
                secs
            ),
            span,
        ));
    }
    if secs > LONG_SLEEP_WARN_SECS {
        Ok(Some(format!(
            "предупреждение[W001]: долгий сон Time.sleep({:.2} с) превышает {:.0} секунд.",
            secs, LONG_SLEEP_WARN_SECS
        )))
    } else {
        Ok(None)
    }
}

pub fn call_time(
    state: &mut TimeState,
    method: &str,
    args: Vec<Value>,
    has_win: bool,
    warnings: &mut Vec<String>,
    span: Span,
) -> MlgResult<Value> {
    match method {
        "sleep" => {
            expect_args(&args, 1, 1, "sleep", span)?;
            let secs = args[0].as_f64(span)?;
            if let Some(w) = check_sleep_duration(secs, span)? {
                warnings.push(w);
            }
            if secs > 0.0 {
                thread::sleep(Duration::from_secs_f64(secs));
            }
            Ok(Value::Void)
        }
        "sleep_ms" => {
            expect_args(&args, 1, 1, "sleep_ms", span)?;
            let ms = args[0].as_i64(span)?;
            if ms < 0 {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    "Длительность sleep_ms не может быть отрицательной",
                    span,
                ));
            }
            if ms > 0 {
                thread::sleep(Duration::from_millis(ms as u64));
            }
            Ok(Value::Void)
        }
        "now" | "utc_now" => {
            expect_args(&args, 0, 0, method, span)?;
            let secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            Ok(Value::Double(secs))
        }
        "now_ms" => {
            expect_args(&args, 0, 0, "now_ms", span)?;
            let ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            Ok(Value::Int(ms))
        }
        "now_ns" => {
            expect_args(&args, 0, 0, "now_ns", span)?;
            let ns = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos() as i64)
                .unwrap_or(0);
            Ok(Value::Int(ns))
        }
        "elapsed" => {
            expect_args(&args, 1, 1, "elapsed", span)?;
            let start = args[0].as_f64(span)?;
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            Ok(Value::Double((now - start).max(0.0)))
        }
        "start_stopwatch" => {
            expect_args(&args, 0, 0, "start_stopwatch", span)?;
            let id = state.next_sw_id;
            state.next_sw_id = state.next_sw_id.saturating_add(1);
            state.stopwatches.insert(
                id,
                StopwatchEntry {
                    start: Instant::now(),
                    elapsed_secs: None,
                },
            );
            state.last_sw_id = Some(id);
            Ok(Value::Int(id))
        }
        "elapsed_stopwatch" => {
            let id = resolve_stopwatch_id(state, &args, "elapsed_stopwatch", span)?;
            let entry = state.stopwatches.get(&id).ok_or_else(|| {
                Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Секундомер #{} не найден", id),
                    span,
                )
            })?;
            let secs = entry
                .elapsed_secs
                .unwrap_or_else(|| entry.start.elapsed().as_secs_f64());
            Ok(Value::Double(secs))
        }
        "stop_stopwatch" => {
            let id = resolve_stopwatch_id(state, &args, "stop_stopwatch", span)?;
            let entry = state.stopwatches.get_mut(&id).ok_or_else(|| {
                Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Секундомер #{} не найден", id),
                    span,
                )
            })?;
            let secs = match entry.elapsed_secs {
                Some(s) => s,
                None => {
                    let s = entry.start.elapsed().as_secs_f64();
                    entry.elapsed_secs = Some(s);
                    s
                }
            };
            Ok(Value::Double(secs))
        }
        "reset_stopwatch" => {
            let id = resolve_stopwatch_id(state, &args, "reset_stopwatch", span)?;
            let entry = state.stopwatches.get_mut(&id).ok_or_else(|| {
                Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Секундомер #{} не найден", id),
                    span,
                )
            })?;
            let prev = entry
                .elapsed_secs
                .unwrap_or_else(|| entry.start.elapsed().as_secs_f64());
            entry.start = Instant::now();
            entry.elapsed_secs = None;
            Ok(Value::Double(prev))
        }
        "utc_datetime" | "to_iso" => {
            expect_args(&args, 0, 1, method, span)?;
            let secs = if args.is_empty() {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0)
            } else {
                parse_timestamp(&args[0], span)? as i64
            };
            let p = utc_parts_from_unix(secs);
            Ok(Value::String(format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
                p.year, p.month, p.day, p.hour, p.minute, p.second
            )))
        }
        "parse_iso" | "parse" => {
            expect_args(&args, 1, 1, method, span)?;
            let s = args[0].as_string(span)?;
            match parse_iso_datetime(&s, span) {
                Ok(ts) => Ok(Value::ResultVal(Ok(Box::new(Value::Double(ts))))),
                Err(d) => Ok(Value::ResultVal(Err(Box::new(Value::FaultObj {
                    error_type: "FormatError".to_string(),
                    message: d.message,
                })))),
            }
        }
        "from_parts" => {
            expect_args(&args, 3, 6, "from_parts", span)?;
            let year = args[0].as_i64(span)?;
            let month = args[1].as_i64(span)?;
            let day = args[2].as_i64(span)?;
            let hour = args.get(3).map(|v| v.as_i64(span)).transpose()?.unwrap_or(0);
            let min = args.get(4).map(|v| v.as_i64(span)).transpose()?.unwrap_or(0);
            let sec = args.get(5).map(|v| v.as_i64(span)).transpose()?.unwrap_or(0);
            if !(1..=12).contains(&month)
                || !(1..=days_in_month_calc(year, month)).contains(&day)
                || !(0..=23).contains(&hour)
                || !(0..=59).contains(&min)
                || !(0..=59).contains(&sec)
            {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    format!(
                        "Недопустимая дата/время: {}-{:02}-{:02} {:02}:{:02}:{:02}",
                        year, month, day, hour, min, sec
                    ),
                    span,
                ));
            }
            let days = days_from_civil(year, month, day);
            Ok(Value::Double(
                days as f64 * 86_400.0 + (hour * 3600 + min * 60 + sec) as f64,
            ))
        }
        "timezone_convert" => {
            expect_args(&args, 2, 2, "timezone_convert", span)?;
            let ts = parse_timestamp(&args[0], span)?;
            let offset_hours = args[1].as_f64(span)?;
            let shifted = (ts + offset_hours * 3600.0) as i64;
            let mut p = utc_parts_from_unix(shifted);
            p.tz_offset_minutes = (offset_hours * 60.0).round() as i32;
            Ok(Value::String(format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02} {}",
                p.year,
                p.month,
                p.day,
                p.hour,
                p.minute,
                p.second,
                format_tz(p.tz_offset_minutes)
            )))
        }
        "weekday_name" => {
            expect_args(&args, 0, 1, "weekday_name", span)?;
            let p = if args.is_empty() {
                require_win_binding(has_win, "weekday_name", span)?;
                current_local_parts()
            } else {
                let ts = parse_timestamp(&args[0], span)? as i64;
                utc_parts_from_unix(ts)
            };
            Ok(Value::String(weekday_ru(p.weekday_sun0).to_string()))
        }
        "is_leap_year" => {
            expect_args(&args, 1, 1, "is_leap_year", span)?;
            let y = args[0].as_i64(span)?;
            Ok(Value::Bool(is_leap(y)))
        }
        "days_in_month" => {
            expect_args(&args, 2, 2, "days_in_month", span)?;
            let y = args[0].as_i64(span)?;
            let m = args[1].as_i64(span)?;
            if !(1..=12).contains(&m) {
                return Err(Diagnostic::error(
                    ErrorKind::MathError,
                    format!("Месяц должен быть 1..12, получено {}", m),
                    span,
                ));
            }
            Ok(Value::Int(days_in_month_calc(y, m)))
        }
        "local_datetime" => {
            expect_args(&args, 0, 0, "local_datetime", span)?;
            require_win_binding(has_win, "local_datetime", span)?;
            let p = current_local_parts();
            Ok(Value::String(format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                p.year, p.month, p.day, p.hour, p.minute, p.second
            )))
        }
        "local_info" => {
            expect_args(&args, 0, 0, "local_info", span)?;
            require_win_binding(has_win, "local_info", span)?;
            let p = current_local_parts();
            let mut map = BTreeMap::new();
            map.insert(
                "date".to_string(),
                Value::String(format!("{:04}-{:02}-{:02}", p.year, p.month, p.day)),
            );
            map.insert(
                "time".to_string(),
                Value::String(format!("{:02}:{:02}:{:02}", p.hour, p.minute, p.second)),
            );
            map.insert("year".to_string(), Value::String(p.year.to_string()));
            map.insert("month".to_string(), Value::String(p.month.to_string()));
            map.insert("day".to_string(), Value::String(p.day.to_string()));
            map.insert("hour".to_string(), Value::String(p.hour.to_string()));
            map.insert("minute".to_string(), Value::String(p.minute.to_string()));
            map.insert("second".to_string(), Value::String(p.second.to_string()));
            map.insert(
                "weekday".to_string(),
                Value::String(weekday_ru(p.weekday_sun0).to_string()),
            );
            map.insert(
                "timezone".to_string(),
                Value::String(format_tz(p.tz_offset_minutes)),
            );
            Ok(Value::Map(Rc::new(RefCell::new(map))))
        }
        "date" => {
            expect_args(&args, 0, 0, "date", span)?;
            require_win_binding(has_win, "date", span)?;
            let p = current_local_parts();
            Ok(Value::String(format!(
                "{:04}-{:02}-{:02}",
                p.year, p.month, p.day
            )))
        }
        "time" => {
            expect_args(&args, 0, 0, "time", span)?;
            require_win_binding(has_win, "time", span)?;
            let p = current_local_parts();
            Ok(Value::String(format!(
                "{:02}:{:02}:{:02}",
                p.hour, p.minute, p.second
            )))
        }
        "timezone" => {
            expect_args(&args, 0, 0, "timezone", span)?;
            require_win_binding(has_win, "timezone", span)?;
            let p = current_local_parts();
            Ok(Value::String(format_tz(p.tz_offset_minutes)))
        }
        "weekday" => {
            expect_args(&args, 0, 0, "weekday", span)?;
            require_win_binding(has_win, "weekday", span)?;
            let p = current_local_parts();
            Ok(Value::String(weekday_ru(p.weekday_sun0).to_string()))
        }
        "format" => {
            expect_args(&args, 1, 2, "format", span)?;
            let pattern = args[0].as_string(span)?;
            let parts = if args.len() == 1 {
                require_win_binding(has_win, "format", span)?;
                current_local_parts()
            } else {
                let ts = parse_timestamp(&args[1], span)?;
                utc_parts_from_unix(ts as i64)
            };
            Ok(Value::String(apply_format(&pattern, parts)))
        }
        "add_seconds" => {
            expect_args(&args, 2, 2, "add_seconds", span)?;
            let ts = parse_timestamp(&args[0], span)?;
            let delta = args[1].as_f64(span)?;
            Ok(Value::Double(ts + delta))
        }
        "sub_seconds" => {
            expect_args(&args, 2, 2, "sub_seconds", span)?;
            let ts = parse_timestamp(&args[0], span)?;
            let delta = args[1].as_f64(span)?;
            Ok(Value::Double(ts - delta))
        }
        "add_minutes" => {
            expect_args(&args, 2, 2, "add_minutes", span)?;
            let ts = parse_timestamp(&args[0], span)?;
            let delta = args[1].as_f64(span)?;
            Ok(Value::Double(ts + delta * 60.0))
        }
        "sub_minutes" => {
            expect_args(&args, 2, 2, "sub_minutes", span)?;
            let ts = parse_timestamp(&args[0], span)?;
            let delta = args[1].as_f64(span)?;
            Ok(Value::Double(ts - delta * 60.0))
        }
        "add_days" => {
            expect_args(&args, 2, 2, "add_days", span)?;
            let ts = parse_timestamp(&args[0], span)?;
            let delta = args[1].as_f64(span)?;
            Ok(Value::Double(ts + delta * 86_400.0))
        }
        "sub_days" => {
            expect_args(&args, 2, 2, "sub_days", span)?;
            let ts = parse_timestamp(&args[0], span)?;
            let delta = args[1].as_f64(span)?;
            Ok(Value::Double(ts - delta * 86_400.0))
        }
        "diff_seconds" => {
            expect_args(&args, 2, 2, "diff_seconds", span)?;
            let a = parse_timestamp(&args[0], span)?;
            let b = parse_timestamp(&args[1], span)?;
            Ok(Value::Double(b - a))
        }
        "diff_days" => {
            expect_args(&args, 2, 2, "diff_days", span)?;
            let a = parse_timestamp(&args[0], span)?;
            let b = parse_timestamp(&args[1], span)?;
            Ok(Value::Double((b - a) / 86_400.0))
        }
        _ => Err(Diagnostic::error(
            ErrorKind::RuntimeError,
            format!("Неизвестный метод 'Time.{}'", method),
            span,
        )),
    }
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

fn days_in_month_calc(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

fn resolve_stopwatch_id(
    state: &TimeState,
    args: &[Value],
    method: &str,
    span: Span,
) -> MlgResult<i64> {
    if args.is_empty() {
        state.last_sw_id.ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::RuntimeError,
                format!(
                    "Секундомер ещё не запущен: сначала вызовите Time.start_stopwatch() перед {}",
                    method
                ),
                span,
            )
        })
    } else if args.len() == 1 {
        args[0].as_i64(span)
    } else {
        Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("Time.{} ожидает 0 или 1 аргумент ([id])", method),
            span,
        ))
    }
}

pub fn parse_timestamp(val: &Value, span: Span) -> MlgResult<f64> {
    match val {
        Value::String(s) => parse_iso_datetime(s, span),
        other => other.as_f64(span),
    }
}

fn parse_iso_datetime(s: &str, span: Span) -> MlgResult<f64> {
    let trimmed = s.trim();
    let (date_part, time_part) = if let Some((d, t)) = trimmed.split_once(' ') {
        (d, Some(t))
    } else if let Some((d, t)) = trimmed.split_once('T') {
        (d, Some(t))
    } else {
        (trimmed, None)
    };
    let d_segs: Vec<&str> = date_part.split('-').collect();
    if d_segs.len() != 3 {
        return Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!(
                "Ожидалось число секунд или дата вида 'YYYY-MM-DD [HH:MM:SS]', получено '{}'",
                s
            ),
            span,
        ));
    }
    let year: i64 = d_segs[0]
        .parse()
        .map_err(|_| Diagnostic::error(ErrorKind::TypeError, "Неверный год в дате", span))?;
    let month: i64 = d_segs[1]
        .parse()
        .map_err(|_| Diagnostic::error(ErrorKind::TypeError, "Неверный месяц в дате", span))?;
    let day: i64 = d_segs[2]
        .parse()
        .map_err(|_| Diagnostic::error(ErrorKind::TypeError, "Неверный день в дате", span))?;
    if !(1..=12).contains(&month) || !(1..=days_in_month_calc(year, month)).contains(&day) {
        return Err(Diagnostic::error(
            ErrorKind::MathError,
            format!("Недопустимая дата '{}'", s),
            span,
        ));
    }
    let mut tz_shift_secs = 0.0f64;
    let (hour, minute, second) = if let Some(tp) = time_part {
        let mut t_clean = tp.trim_end_matches('Z').to_string();
        if let Some(plus_pos) = t_clean.rfind('+') {
            if let Ok(off) = parse_hhmm_offset(&t_clean[plus_pos + 1..]) {
                tz_shift_secs = off;
                t_clean.truncate(plus_pos);
            }
        } else if let Some(minus_pos) = t_clean.rfind('-') {
            if minus_pos > 0 {
                if let Ok(off) = parse_hhmm_offset(&t_clean[minus_pos + 1..]) {
                    tz_shift_secs = -off;
                    t_clean.truncate(minus_pos);
                }
            }
        }
        let t_segs: Vec<&str> = t_clean.split(':').collect();
        if t_segs.len() < 2 || t_segs.len() > 3 {
            return Err(Diagnostic::error(
                ErrorKind::TypeError,
                format!("Неверный формат времени в '{}'", s),
                span,
            ));
        }
        let h: i64 = t_segs[0].parse().map_err(|_| {
            Diagnostic::error(ErrorKind::TypeError, "Неверный час во времени", span)
        })?;
        let m: i64 = t_segs[1].parse().map_err(|_| {
            Diagnostic::error(ErrorKind::TypeError, "Неверные минуты во времени", span)
        })?;
        let sec: f64 = if t_segs.len() == 3 {
            t_segs[2].parse().map_err(|_| {
                Diagnostic::error(ErrorKind::TypeError, "Неверные секунды во времени", span)
            })?
        } else {
            0.0
        };
        if !(0..=23).contains(&h) || !(0..=59).contains(&m) || !(0.0..60.0).contains(&sec) {
            return Err(Diagnostic::error(
                ErrorKind::MathError,
                format!("Недопустимое время '{}'", s),
                span,
            ));
        }
        (h, m, sec)
    } else {
        (0, 0, 0.0)
    };
    let days = days_from_civil(year, month, day);
    Ok(days as f64 * 86_400.0 + (hour * 3600 + minute * 60) as f64 + second - tz_shift_secs)
}

fn parse_hhmm_offset(s: &str) -> Result<f64, ()> {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 2 {
        return Err(());
    }
    let hh: f64 = parts[0].parse().map_err(|_| ())?;
    let mm: f64 = parts[1].parse().map_err(|_| ())?;
    Ok(hh * 3600.0 + mm * 60.0)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z_in: i64) -> (i32, u32, u32) {
    let z = z_in + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if m <= 2 { y + 1 } else { y };
    (yr as i32, m as u32, d as u32)
}

pub fn utc_parts_from_unix(secs: i64) -> DateTimeParts {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = (rem / 3600) as u32;
    let minute = ((rem % 3600) / 60) as u32;
    let second = (rem % 60) as u32;
    let (year, month, day) = civil_from_days(days);
    let weekday_sun0 = (days + 4).rem_euclid(7) as u32;
    DateTimeParts {
        year,
        month,
        day,
        hour,
        minute,
        second,
        weekday_sun0,
        tz_offset_minutes: 0,
    }
}

fn weekday_ru(sun0: u32) -> &'static str {
    match sun0 % 7 {
        0 => "Воскресенье",
        1 => "Понедельник",
        2 => "Вторник",
        3 => "Среда",
        4 => "Четверг",
        5 => "Пятница",
        _ => "Суббота",
    }
}

fn format_tz(offset_min: i32) -> String {
    let sign = if offset_min >= 0 { '+' } else { '-' };
    let abs = offset_min.abs();
    format!("UTC{}{:02}:{:02}", sign, abs / 60, abs % 60)
}

fn apply_format(pattern: &str, p: DateTimeParts) -> String {
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            if let Some(&next) = chars.peek() {
                chars.next();
                match next {
                    'Y' => out.push_str(&format!("{:04}", p.year)),
                    'm' => out.push_str(&format!("{:02}", p.month)),
                    'd' => out.push_str(&format!("{:02}", p.day)),
                    'H' => out.push_str(&format!("{:02}", p.hour)),
                    'M' => out.push_str(&format!("{:02}", p.minute)),
                    'S' => out.push_str(&format!("{:02}", p.second)),
                    'A' => out.push_str(weekday_ru(p.weekday_sun0)),
                    'z' => out.push_str(&format_tz(p.tz_offset_minutes)),
                    '%' => out.push('%'),
                    other => {
                        out.push('%');
                        out.push(other);
                    }
                }
            } else {
                out.push('%');
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(unix)]
pub fn current_local_parts() -> DateTimeParts {
    use std::ffi::c_int;
    #[repr(C)]
    struct RawTm {
        tm_sec: c_int,
        tm_min: c_int,
        tm_hour: c_int,
        tm_mday: c_int,
        tm_mon: c_int,
        tm_year: c_int,
        tm_wday: c_int,
        tm_yday: c_int,
        tm_isdst: c_int,
        #[cfg(target_os = "linux")]
        _pad: [isize; 2],
        #[cfg(not(target_os = "linux"))]
        _pad: [isize; 4],
    }

    extern "C" {
        fn time(t: *mut isize) -> isize;
        fn localtime_r(timep: *const isize, result: *mut RawTm) -> *mut RawTm;
    }

    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    unsafe {
        let mut t: isize = 0;
        time(&mut t);
        let mut tm = std::mem::zeroed::<RawTm>();
        if localtime_r(&t, &mut tm).is_null() {
            return utc_parts_from_unix(now_unix);
        }
        let year = tm.tm_year + 1900;
        let month = (tm.tm_mon + 1).max(1) as u32;
        let day = tm.tm_mday.max(1) as u32;
        let hour = tm.tm_hour.max(0) as u32;
        let minute = tm.tm_min.max(0) as u32;
        let second = tm.tm_sec.clamp(0, 59) as u32;
        let weekday_sun0 = tm.tm_wday.max(0) as u32;

        let local_as_unix = days_from_civil(year as i64, month as i64, day as i64) * 86_400
            + (hour as i64) * 3600
            + (minute as i64) * 60
            + (second as i64);
        let diff_min = ((local_as_unix - (t as i64)) as f64 / 60.0).round() as i32;

        DateTimeParts {
            year,
            month,
            day,
            hour,
            minute,
            second,
            weekday_sun0,
            tz_offset_minutes: diff_min,
        }
    }
}

#[cfg(windows)]
pub fn current_local_parts() -> DateTimeParts {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SystemTimeWin {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(lp_st: *mut SystemTimeWin);
        fn GetSystemTime(lp_st: *mut SystemTimeWin);
    }

    let mut local = SystemTimeWin {
        w_year: 1970,
        w_month: 1,
        w_day_of_week: 4,
        w_day: 1,
        w_hour: 0,
        w_minute: 0,
        w_second: 0,
        w_milliseconds: 0,
    };
    let mut utc = local;
    unsafe {
        GetLocalTime(&mut local);
        GetSystemTime(&mut utc);
    }
    let local_sec = days_from_civil(
        local.w_year as i64,
        local.w_month as i64,
        local.w_day as i64,
    ) * 86_400
        + (local.w_hour as i64) * 3600
        + (local.w_minute as i64) * 60
        + (local.w_second as i64);
    let utc_sec = days_from_civil(utc.w_year as i64, utc.w_month as i64, utc.w_day as i64) * 86_400
        + (utc.w_hour as i64) * 3600
        + (utc.w_minute as i64) * 60
        + (utc.w_second as i64);
    let tz_min = ((local_sec - utc_sec) as f64 / 60.0).round() as i32;

    DateTimeParts {
        year: local.w_year as i32,
        month: local.w_month as u32,
        day: local.w_day as u32,
        hour: local.w_hour as u32,
        minute: local.w_minute as u32,
        second: local.w_second as u32,
        weekday_sun0: local.w_day_of_week as u32,
        tz_offset_minutes: tz_min,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_time_now_and_utc_iso() {
        let mut st = TimeState::new();
        let mut warns = Vec::new();
        let iso = call_time(
            &mut st,
            "to_iso",
            vec![Value::Int(0)],
            false,
            &mut warns,
            Span::unknown(),
        )
        .unwrap()
        .as_string(Span::unknown())
        .unwrap();
        assert_eq!(iso, "1970-01-01T00:00:00Z");
    }

    #[test]
    fn test_time_from_parts_and_leap() {
        let mut st = TimeState::new();
        let mut warns = Vec::new();
        let leap = call_time(
            &mut st,
            "is_leap_year",
            vec![Value::Int(2024)],
            false,
            &mut warns,
            Span::unknown(),
        )
        .unwrap();
        assert_eq!(leap, Value::Bool(true));
    }
}
