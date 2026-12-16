use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use rand::Rng;
use rodio::buffer::SamplesBuffer;
use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufReader, Write};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Состояние воспроизведения отдельного аудиопотока.
struct AudioTrack {
    sink: Sink,
    path: String,
    duration_ms: u64,
    looped: bool,
    started_at: Instant,
}

/// Реестр аудиоустройств и активных аудиодорожек (B6: `Audio@1.0`).
pub struct AudioRegistry {
    next_id: u64,
    stream: Option<(OutputStream, OutputStreamHandle)>,
    tracks: HashMap<u64, AudioTrack>,
}

impl Default for AudioRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioRegistry {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            stream: None,
            tracks: HashMap::new(),
        }
    }

    fn ensure_stream(&mut self, span: Span) -> MlgResult<&OutputStreamHandle> {
        if self.stream.is_none() {
            let pair = OutputStream::try_default().map_err(|e| {
                Diagnostic::error(
                    ErrorKind::AudioError,
                    format!(
                        "Не удалось инициализировать аудиоустройство вывода (возможно, headless-среда): {}",
                        e
                    ),
                    span,
                )
            })?;
            self.stream = Some(pair);
        }
        self.stream
            .as_ref()
            .map(|(_, h)| h)
            .ok_or_else(|| Diagnostic::error(ErrorKind::AudioError, "Аудиопоток недоступен", span))
    }
}

fn ok_val(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}

fn audio_err(msg: impl Into<String>) -> Value {
    Value::ResultVal(Err(Box::new(Value::FaultObj {
        error_type: "AudioError".to_string(),
        message: msg.into(),
    })))
}

fn extract_audio_id(v: &Value, span: Span) -> MlgResult<u64> {
    match v {
        Value::AudioHandle(id) => Ok(*id),
        Value::Int(id) if *id > 0 => Ok(*id as u64),
        other => Err(Diagnostic::error(
            ErrorKind::TypeError,
            format!("Ожидался дескриптор AudioHandle, получено '{}'", other),
            span,
        )),
    }
}

/// Генерирует моно-сэмплы заданной формы волны в диапазоне `-1.0..=1.0`.
pub fn generate_waveform(
    wave: &str,
    freq_hz: f64,
    duration_ms: u64,
    volume: f64,
    sample_rate: u32,
) -> MlgResult<Vec<f32>> {
    if !(20.0..=20000.0).contains(&freq_hz) && wave != "noise" {
        return Err(Diagnostic::error(
            ErrorKind::AudioError,
            format!(
                "Частота {} Гц вне допустимого диапазона 20..20000 Гц",
                freq_hz
            ),
            Span::unknown(),
        ));
    }
    if duration_ms == 0 || duration_ms > 300_000 {
        return Err(Diagnostic::error(
            ErrorKind::AudioError,
            "Длительность тона должна быть от 1 мс до 300000 мс",
            Span::unknown(),
        ));
    }
    let vol = volume.clamp(0.0, 1.0) as f32;
    let total_samples = ((sample_rate as u64 * duration_ms) / 1000) as usize;
    let mut out = Vec::with_capacity(total_samples);
    let mut rng = rand::thread_rng();
    let norm_kind = wave.trim().to_ascii_lowercase();
    for i in 0..total_samples {
        let t = i as f64 / sample_rate as f64;
        let phase = (t * freq_hz) % 1.0;
        let raw = match norm_kind.as_str() {
            "sine" | "sin" | "синус" => (2.0 * std::f64::consts::PI * freq_hz * t).sin(),
            "square" | "sq" | "прямоугольник" => {
                if phase < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            "saw" | "sawtooth" | "пила" => 2.0 * phase - 1.0,
            "triangle" | "tri" | "треугольник" => 1.0 - 4.0 * (phase - 0.5).abs(),
            "noise" | "шум" => rng.gen_range(-1.0..=1.0),
            other => {
                return Err(Diagnostic::error(
                    ErrorKind::AudioError,
                    format!(
                        "Неизвестная форма волны '{}'. Допустимо: sine, square, saw, triangle, noise",
                        other
                    ),
                    Span::unknown(),
                ));
            }
        };
        // Мягкое сглаживание на краях (5 мс fade-in/fade-out) против щелчков
        let fade_samples = ((sample_rate as f64 * 0.005) as usize).min(total_samples / 2).max(1);
        let env = if i < fade_samples {
            i as f32 / fade_samples as f32
        } else if i + fade_samples >= total_samples {
            (total_samples - 1 - i) as f32 / fade_samples as f32
        } else {
            1.0
        };
        out.push((raw as f32) * vol * env);
    }
    Ok(out)
}

/// Записывает 16-битный моно/стерео PCM WAV-файл без внешних зависимостей.
pub fn write_pcm_wav(path: &str, sample_rate: u32, channels: u16, samples_i16: &[i16]) -> Result<(), String> {
    let mut file = File::create(path).map_err(|e| format!("Не удалось создать WAV '{}': {}", path, e))?;
    let data_bytes = (samples_i16.len() * 2) as u32;
    let byte_rate = sample_rate * (channels as u32) * 2;
    let block_align = channels * 2;
    let riff_size = 36u32.saturating_add(data_bytes);

    let mut header = Vec::with_capacity(44);
    header.extend_from_slice(b"RIFF");
    header.extend_from_slice(&riff_size.to_le_bytes());
    header.extend_from_slice(b"WAVE");
    header.extend_from_slice(b"fmt ");
    header.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    header.extend_from_slice(&1u16.to_le_bytes()); // PCM format = 1
    header.extend_from_slice(&channels.to_le_bytes());
    header.extend_from_slice(&sample_rate.to_le_bytes());
    header.extend_from_slice(&byte_rate.to_le_bytes());
    header.extend_from_slice(&block_align.to_le_bytes());
    header.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    header.extend_from_slice(b"data");
    header.extend_from_slice(&data_bytes.to_le_bytes());

    file.write_all(&header)
        .map_err(|e| format!("Ошибка записи заголовка WAV '{}': {}", path, e))?;
    let mut bytes = Vec::with_capacity(samples_i16.len() * 2);
    for s in samples_i16 {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    file.write_all(&bytes)
        .map_err(|e| format!("Ошибка записи аудиоданных WAV '{}': {}", path, e))?;
    Ok(())
}

/// Диспетчер вызовов библиотеки `Audio@1.0`.
pub fn call_audio(
    reg: &mut AudioRegistry,
    func: &str,
    args: &[Value],
    span: Span,
) -> MlgResult<Value> {
    match func {
        "play" => {
            if args.is_empty() {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Audio.play(path, [loop]) требует путь к файлу",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            let looped = args.get(1).map(|v| v.as_bool(span)).transpose()?.unwrap_or(false);
            let file = match File::open(&path) {
                Ok(f) => f,
                Err(e) => return Ok(audio_err(format!("Не удалось открыть аудиофайл '{}': {}", path, e))),
            };
            let decoder = match Decoder::new(BufReader::new(file)) {
                Ok(d) => d,
                Err(e) => {
                    return Ok(audio_err(format!(
                        "Не удалось декодировать аудиофайл '{}': {}",
                        path, e
                    )));
                }
            };
            let duration_ms = decoder
                .total_duration()
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let handle = match reg.ensure_stream(span) {
                Ok(h) => h.clone(),
                Err(d) => return Ok(audio_err(d.message)),
            };
            let sink = match Sink::try_new(&handle) {
                Ok(s) => s,
                Err(e) => return Ok(audio_err(format!("Ошибка создания аудиопотока: {}", e))),
            };
            if looped {
                sink.append(decoder.repeat_infinite());
            } else {
                sink.append(decoder);
            }
            let id = reg.next_id;
            reg.next_id += 1;
            reg.tracks.insert(
                id,
                AudioTrack {
                    sink,
                    path,
                    duration_ms,
                    looped,
                    started_at: Instant::now(),
                },
            );
            Ok(ok_val(Value::AudioHandle(id)))
        }
        "pause" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Audio.pause(handle) требует 1 аргумент", span));
            }
            let id = extract_audio_id(&args[0], span)?;
            let track = reg.tracks.get(&id).ok_or_else(|| {
                Diagnostic::error(ErrorKind::AudioError, format!("Аудиопоток #{} не найден", id), span)
            })?;
            track.sink.pause();
            Ok(Value::Void)
        }
        "resume" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Audio.resume(handle) требует 1 аргумент", span));
            }
            let id = extract_audio_id(&args[0], span)?;
            let track = reg.tracks.get(&id).ok_or_else(|| {
                Diagnostic::error(ErrorKind::AudioError, format!("Аудиопоток #{} не найден", id), span)
            })?;
            track.sink.play();
            Ok(Value::Void)
        }
        "stop" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Audio.stop(handle) требует 1 аргумент", span));
            }
            let id = extract_audio_id(&args[0], span)?;
            if let Some(track) = reg.tracks.remove(&id) {
                track.sink.stop();
            }
            Ok(Value::Void)
        }
        "set_volume" | "volume" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Audio.set_volume(handle, vol) требует 2 аргумента", span));
            }
            let id = extract_audio_id(&args[0], span)?;
            let vol = args[1].as_f64(span)?.clamp(0.0, 2.0) as f32;
            let track = reg.tracks.get(&id).ok_or_else(|| {
                Diagnostic::error(ErrorKind::AudioError, format!("Аудиопоток #{} не найден", id), span)
            })?;
            track.sink.set_volume(vol);
            Ok(Value::Void)
        }
        "get_volume" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Audio.get_volume(handle) требует 1 аргумент", span));
            }
            let id = extract_audio_id(&args[0], span)?;
            let track = reg.tracks.get(&id).ok_or_else(|| {
                Diagnostic::error(ErrorKind::AudioError, format!("Аудиопоток #{} не найден", id), span)
            })?;
            Ok(Value::Double(track.sink.volume() as f64))
        }
        "set_speed" | "speed" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Audio.set_speed(handle, speed) требует 2 аргумента", span));
            }
            let id = extract_audio_id(&args[0], span)?;
            let speed = args[1].as_f64(span)?.clamp(0.1, 4.0) as f32;
            let track = reg.tracks.get(&id).ok_or_else(|| {
                Diagnostic::error(ErrorKind::AudioError, format!("Аудиопоток #{} не найден", id), span)
            })?;
            track.sink.set_speed(speed);
            Ok(Value::Void)
        }
        "position_ms" | "position" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Audio.position(handle) требует 1 аргумент", span));
            }
            let id = extract_audio_id(&args[0], span)?;
            let track = reg.tracks.get(&id).ok_or_else(|| {
                Diagnostic::error(ErrorKind::AudioError, format!("Аудиопоток #{} не найден", id), span)
            })?;
            let pos = track.sink.get_pos().as_millis() as i64;
            Ok(Value::Int(pos))
        }
        "duration_ms" | "duration" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Audio.duration(handle) требует 1 аргумент", span));
            }
            let id = extract_audio_id(&args[0], span)?;
            let track = reg.tracks.get(&id).ok_or_else(|| {
                Diagnostic::error(ErrorKind::AudioError, format!("Аудиопоток #{} не найден", id), span)
            })?;
            Ok(Value::Int(track.duration_ms as i64))
        }
        "is_playing" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Audio.is_playing(handle) требует 1 аргумент", span));
            }
            let id = extract_audio_id(&args[0], span)?;
            if let Some(track) = reg.tracks.get(&id) {
                Ok(Value::Bool(!track.sink.empty() && !track.sink.is_paused()))
            } else {
                Ok(Value::Bool(false))
            }
        }
        "wait" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Audio.wait(handle) требует 1 аргумент", span));
            }
            let id = extract_audio_id(&args[0], span)?;
            if let Some(track) = reg.tracks.get(&id) {
                if !track.looped {
                    track.sink.sleep_until_end();
                }
            }
            Ok(Value::Void)
        }
        "info" => {
            if args.is_empty() {
                return Err(Diagnostic::error(ErrorKind::TypeError, "Audio.info(handle) требует 1 аргумент", span));
            }
            let id = extract_audio_id(&args[0], span)?;
            let track = reg.tracks.get(&id).ok_or_else(|| {
                Diagnostic::error(ErrorKind::AudioError, format!("Аудиопоток #{} не найден", id), span)
            })?;
            let mut map = BTreeMap::new();
            map.insert("path".to_string(), Value::String(track.path.clone()));
            map.insert("duration_ms".to_string(), Value::Int(track.duration_ms as i64));
            map.insert("position_ms".to_string(), Value::Int(track.sink.get_pos().as_millis() as i64));
            map.insert("volume".to_string(), Value::Double(track.sink.volume() as f64));
            map.insert("speed".to_string(), Value::Double(track.sink.speed() as f64));
            map.insert("paused".to_string(), Value::Bool(track.sink.is_paused()));
            map.insert("loop".to_string(), Value::Bool(track.looped));
            map.insert("elapsed_ms".to_string(), Value::Int(track.started_at.elapsed().as_millis() as i64));
            Ok(Value::Map(Rc::new(RefCell::new(map))))
        }
        "tone" => {
            if args.len() < 3 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Audio.tone(wave, freq_hz, duration_ms, [volume]) требует 3..4 аргумента",
                    span,
                ));
            }
            let wave = args[0].as_string(span)?;
            let freq = args[1].as_f64(span)?;
            let dur_ms = args[2].as_i64(span)?.max(1) as u64;
            let vol = args.get(3).map(|v| v.as_f64(span)).transpose()?.unwrap_or(0.5);
            let samples = generate_waveform(&wave, freq, dur_ms, vol, 44100)?;
            let handle = match reg.ensure_stream(span) {
                Ok(h) => h.clone(),
                Err(d) => return Ok(audio_err(d.message)),
            };
            let sink = match Sink::try_new(&handle) {
                Ok(s) => s,
                Err(e) => return Ok(audio_err(format!("Ошибка создания аудиопотока: {}", e))),
            };
            let buf = SamplesBuffer::new(1, 44100, samples);
            sink.append(buf);
            let id = reg.next_id;
            reg.next_id += 1;
            reg.tracks.insert(
                id,
                AudioTrack {
                    sink,
                    path: format!("synth:{}:{}Hz", wave, freq),
                    duration_ms: dur_ms,
                    looped: false,
                    started_at: Instant::now(),
                },
            );
            Ok(ok_val(Value::AudioHandle(id)))
        }
        "write_tone_wav" => {
            if args.len() < 4 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Audio.write_tone_wav(path, wave, freq_hz, duration_ms, [volume]) требует 4..5 аргументов",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            let wave = args[1].as_string(span)?;
            let freq = args[2].as_f64(span)?;
            let dur_ms = args[3].as_i64(span)?.max(1) as u64;
            let vol = args.get(4).map(|v| v.as_f64(span)).transpose()?.unwrap_or(0.6);
            let samples_f32 = generate_waveform(&wave, freq, dur_ms, vol, 44100)?;
            let samples_i16: Vec<i16> = samples_f32
                .into_iter()
                .map(|s| (s.clamp(-1.0, 1.0) * (i16::MAX as f32)) as i16)
                .collect();
            match write_pcm_wav(&path, 44100, 1, &samples_i16) {
                Ok(()) => Ok(ok_val(Value::Bool(true))),
                Err(e) => Ok(audio_err(e)),
            }
        }
        "list_devices" => {
            let host = rodio::cpal::default_host();
            let mut list = Vec::new();
            if let Ok(devs) = host.output_devices() {
                for dev in devs {
                    let name = dev.name().unwrap_or_else(|_| "<output>".to_string());
                    let mut m = BTreeMap::new();
                    m.insert("name".to_string(), Value::String(name));
                    m.insert("kind".to_string(), Value::String("output".to_string()));
                    list.push(Value::Map(Rc::new(RefCell::new(m))));
                }
            }
            if let Ok(devs) = host.input_devices() {
                for dev in devs {
                    let name = dev.name().unwrap_or_else(|_| "<input>".to_string());
                    let mut m = BTreeMap::new();
                    m.insert("name".to_string(), Value::String(name));
                    m.insert("kind".to_string(), Value::String("input".to_string()));
                    list.push(Value::Map(Rc::new(RefCell::new(m))));
                }
            }
            Ok(Value::Array(Rc::new(RefCell::new(list))))
        }
        "record_wav" => {
            if args.len() < 2 {
                return Err(Diagnostic::error(
                    ErrorKind::TypeError,
                    "Audio.record_wav(path, duration_ms) требует 2 аргумента",
                    span,
                ));
            }
            let path = args[0].as_string(span)?;
            let dur_ms = args[1].as_i64(span)?.clamp(50, 120_000) as u64;
            let host = rodio::cpal::default_host();
            let device = match host.default_input_device() {
                Some(d) => d,
                None => {
                    return Ok(audio_err(
                        "Устройство записи (микрофон) не найдено в системе",
                    ))
                }
            };
            let config = match device.default_input_config() {
                Ok(c) => c,
                Err(e) => {
                    return Ok(audio_err(format!(
                        "Не удалось получить конфигурацию микрофона: {}",
                        e
                    )))
                }
            };
            let sample_rate = config.sample_rate().0;
            let channels = config.channels();
            let recorded: Arc<Mutex<Vec<i16>>> = Arc::new(Mutex::new(Vec::new()));
            let rec_clone = Arc::clone(&recorded);

            let stream_res = match config.sample_format() {
                rodio::cpal::SampleFormat::I16 => device.build_input_stream(
                    &config.into(),
                    move |data: &[i16], _| {
                        if let Ok(mut buf) = rec_clone.lock() {
                            buf.extend_from_slice(data);
                        }
                    },
                    |_| {},
                    None,
                ),
                rodio::cpal::SampleFormat::F32 => device.build_input_stream(
                    &config.into(),
                    move |data: &[f32], _| {
                        if let Ok(mut buf) = rec_clone.lock() {
                            for &s in data {
                                buf.push((s.clamp(-1.0, 1.0) * (i16::MAX as f32)) as i16);
                            }
                        }
                    },
                    |_| {},
                    None,
                ),
                rodio::cpal::SampleFormat::U16 => device.build_input_stream(
                    &config.into(),
                    move |data: &[u16], _| {
                        if let Ok(mut buf) = rec_clone.lock() {
                            for &s in data {
                                buf.push((s as i32 - 32768) as i16);
                            }
                        }
                    },
                    |_| {},
                    None,
                ),
                other => {
                    return Ok(audio_err(format!(
                        "Неподдерживаемый формат аудиосэмплов микрофона: {:?}",
                        other
                    )));
                }
            };
            let stream = match stream_res {
                Ok(s) => s,
                Err(e) => return Ok(audio_err(format!("Ошибка открытия потока записи: {}", e))),
            };
            if let Err(e) = stream.play() {
                return Ok(audio_err(format!("Ошибка запуска записи: {}", e)));
            }
            std::thread::sleep(Duration::from_millis(dur_ms));
            drop(stream);

            let samples = recorded
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            match write_pcm_wav(&path, sample_rate, channels, &samples) {
                Ok(()) => Ok(ok_val(Value::Int(samples.len() as i64))),
                Err(e) => Ok(audio_err(e)),
            }
        }
        other => Err(Diagnostic::error(
            ErrorKind::AudioError,
            format!("Неизвестная функция Audio.{}", other),
            span,
        )),
    }
}
