use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};

/// Целевая архитектура сборки, задаваемая флагом `--target-arch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetArch {
    Auto,
    X86,
    X64,
}

impl TargetArch {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "auto" => Some(TargetArch::Auto),
            "x86" | "win32" | "32" => Some(TargetArch::X86),
            "x64" | "win64" | "64" | "x86_64" | "amd64" => Some(TargetArch::X64),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            TargetArch::Auto => "auto",
            TargetArch::X86 => "x86",
            TargetArch::X64 => "x64",
        }
    }
}

/// Возможности архитектуры текущей системы (для проверки `Win32`/`Win64`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostArchCaps {
    pub os: &'static str,
    pub cpu_arch: &'static str,
    pub pointer_width: usize,
    pub supports_32bit: bool,
    pub supports_64bit: bool,
    pub wow64_active: bool,
}

impl HostArchCaps {
    /// Определяет реальную архитектуру процессора и поддержку 32/64-бит на текущем устройстве.
    pub fn detect() -> Self {
        let arch = std::env::consts::ARCH;
        let ptr_width = if cfg!(target_pointer_width = "64") {
            64
        } else {
            32
        };

        #[cfg(windows)]
        {
            let (wow64, supports_32, supports_64) = detect_windows_arch(arch, ptr_width);
            return Self {
                os: std::env::consts::OS,
                cpu_arch: arch,
                pointer_width: ptr_width,
                supports_32bit: supports_32,
                supports_64bit: supports_64,
                wow64_active: wow64,
            };
        }

        #[cfg(not(windows))]
        {
            let supports_64 = ptr_width == 64 || arch == "x86_64" || arch == "aarch64";
            let supports_32 = ptr_width == 32
                || (std::env::consts::OS == "linux" && arch == "x86_64")
                || arch == "x86";
            Self {
                os: std::env::consts::OS,
                cpu_arch: arch,
                pointer_width: ptr_width,
                supports_32bit: supports_32,
                supports_64bit: supports_64,
                wow64_active: false,
            }
        }
    }
}

#[cfg(windows)]
fn detect_windows_arch(arch: &str, ptr_width: usize) -> (bool, bool, bool) {
    // Пытаемся вызвать IsWow64Process2 динамически из kernel32.dll,
    // чтобы корректно определить поддержку 32/64-бит и WOW64 без риска сбоя на старых версиях.
    use std::ffi::c_void;

    type FnGetCurrentProcess = unsafe extern "system" fn() -> *mut c_void;
    type FnIsWow64Process2 = unsafe extern "system" fn(*mut c_void, *mut u16, *mut u16) -> i32;
    type FnIsWow64Process = unsafe extern "system" fn(*mut c_void, *mut i32) -> i32;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleA(lp_module_name: *const u8) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *mut c_void;
        fn GetCurrentProcess() -> *mut c_void;
    }

    let mut is_wow64 = false;
    let mut supports_64 = ptr_width == 64 || arch == "x86_64" || arch == "aarch64";
    let mut supports_32 = ptr_width == 32 || arch == "x86" || arch == "x86_64";

    unsafe {
        let h_k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
        if !h_k32.is_null() {
            let proc2 = GetProcAddress(h_k32, b"IsWow64Process2\0".as_ptr());
            let proc_handle: *mut c_void = GetCurrentProcess();
            if !proc2.is_null() {
                let func: FnIsWow64Process2 = std::mem::transmute(proc2);
                let mut process_machine: u16 = 0;
                let mut native_machine: u16 = 0;
                if func(proc_handle, &mut process_machine, &mut native_machine) != 0 {
                    // 0x8664 = AMD64, 0xAA64 = ARM64, 0x014C = x86
                    supports_64 = native_machine == 0x8664 || native_machine == 0xAA64;
                    is_wow64 = process_machine != 0;
                    supports_32 = native_machine == 0x014C || native_machine == 0x8664;
                }
            } else {
                let proc1 = GetProcAddress(h_k32, b"IsWow64Process\0".as_ptr());
                if !proc1.is_null() {
                    let func: FnIsWow64Process = std::mem::transmute(proc1);
                    let mut wow_flag: i32 = 0;
                    if func(proc_handle, &mut wow_flag) != 0 && wow_flag != 0 {
                        is_wow64 = true;
                        supports_64 = true;
                    }
                }
            }
        }
        let _ = std::mem::size_of::<FnGetCurrentProcess>();
    }

    (is_wow64, supports_32, supports_64)
}

/// Проверяет возможность подключения `Win32@1.0` при `vault<...>::bind`.
pub fn validate_win32_binding(
    target_arch: TargetArch,
    caps: HostArchCaps,
    span: Span,
) -> MlgResult<()> {
    if target_arch == TargetArch::X64 {
        return Err(Diagnostic::error_with_details(
            "E042",
            ErrorKind::ArchitectureError,
            "Программа требует поддержки 32-разрядных программ (библиотека Win32@1.0 несовместима с целью сборки --target-arch=x64).",
            "Используйте универсальную библиотеку Win@1.0 или Win64@1.0, либо выберите --target-arch=x86.",
            span,
        ));
    }
    if !caps.supports_32bit {
        return Err(Diagnostic::error_with_details(
            "E042",
            ErrorKind::ArchitectureError,
            "Программа требует поддержки 32-разрядных программ (WOW64/x86). На данной системе 32-разрядный режим недоступен.",
            "Используйте универсальную библиотеку Win@1.0 или Win64@1.0 либо запустите программу на системе с поддержкой 32-бит (WOW64).",
            span,
        ));
    }
    Ok(())
}

/// Информация о модуле Win32.
pub fn win32_pointer_bits() -> i64 {
    32
}
