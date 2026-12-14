use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_win32::{HostArchCaps, TargetArch};

/// Проверяет возможность подключения `Win64@1.0` при `vault<...>::bind`.
pub fn validate_win64_binding(
    target_arch: TargetArch,
    caps: HostArchCaps,
    span: Span,
) -> MlgResult<()> {
    if target_arch == TargetArch::X86 {
        return Err(Diagnostic::error_with_details(
            "E041",
            ErrorKind::ArchitectureError,
            "Программа требует 64-разрядную систему. Обновите устройство или процессор либо используйте библиотеку Win32 (задана цель сборки --target-arch=x86).",
            "Используйте универсальную библиотеку Win@1.0 или Win32@1.0, либо собирайте с --target-arch=x64.",
            span,
        ));
    }
    if !caps.supports_64bit {
        return Err(Diagnostic::error_with_details(
            "E041",
            ErrorKind::ArchitectureError,
            "Программа требует 64-разрядную систему. Обновите устройство или процессор либо используйте библиотеку Win32.",
            "Переключите импорт на Win@1.0 или Win32@1.0 либо запустите программу на 64-разрядной ОС.",
            span,
        ));
    }
    Ok(())
}

/// Информация о модуле Win64.
pub fn win64_pointer_bits() -> i64 {
    64
}
