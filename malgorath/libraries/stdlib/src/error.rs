use serde::{Deserialize, Serialize};
use std::fmt;

/// Уровень допуска программы или отдельной функции `seal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ClearanceLevel {
    User = 0,
    Kernel = 1,
    Root = 2,
}

impl ClearanceLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            ClearanceLevel::User => "user",
            ClearanceLevel::Kernel => "kernel",
            ClearanceLevel::Root => "root",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "user" => Some(ClearanceLevel::User),
            "kernel" => Some(ClearanceLevel::Kernel),
            "root" => Some(ClearanceLevel::Root),
            _ => None,
        }
    }
}

/// Позиция токена или узла AST в исходном коде.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub line: usize,
    pub column: usize,
    pub length: usize,
}

impl Span {
    pub fn new(line: usize, column: usize, length: usize) -> Self {
        Self {
            line: line.max(1),
            column: column.max(1),
            length: length.max(1),
        }
    }

    pub fn unknown() -> Self {
        Self {
            line: 1,
            column: 1,
            length: 1,
        }
    }
}

/// Уровень серьёзности диагностического сообщения.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    Error,
    Warning,
}

/// Кадр стека вызовов для подробных сообщений об ошибках во время выполнения.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackFrame {
    pub function: String,
    pub file: Option<String>,
    pub line: usize,
    pub column: usize,
}

impl StackFrame {
    pub fn new(
        function: impl Into<String>,
        file: Option<String>,
        line: usize,
        column: usize,
    ) -> Self {
        Self {
            function: function.into(),
            file,
            line: line.max(1),
            column: column.max(1),
        }
    }
}

/// Категории ошибок языка Malgorath v3.4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorKind {
    LexError,
    ParseError,
    PrologueError,
    TerminatorMismatch,
    MissingCostAnnotation,
    BudgetExceededError,
    MutabilityError,
    MemoryTierError,
    PurityViolationError,
    StackDepthFault,
    InvariantViolationError,
    CastRequiredError,
    ArenaError,
    MissingSealErr,
    TypeError,
    ClearanceError,
    VisibilityError,
    MathError,
    SystemError,
    RuntimeError,
    BytecodeError,
    IoError,
    OverflowError,
    ArchitectureError,
    ConflictingArchitectureError,
    UnwrapError,
    VersionError,
    AccessDenied,
    TraitError,
    TraitConflict,
    MemoryError,
    PackageError,
    NetworkError,
    AudioError,
    ArchiveError,
    ControlError,
    TimeoutError,
    FormatError,
    RegexError,
    DatabaseError,
    GuiError,
    ArrowError,
    UnsupportedError,
    Warning,
}

impl ErrorKind {
    /// Код ошибки по умолчанию для данной категории.
    pub fn default_code(&self) -> &'static str {
        match self {
            ErrorKind::LexError => "E001",
            ErrorKind::ParseError => "E002",
            ErrorKind::PrologueError => "E003",
            ErrorKind::TerminatorMismatch => "E004",
            ErrorKind::MissingCostAnnotation => "E005",
            ErrorKind::BudgetExceededError => "E006",
            ErrorKind::MutabilityError => "E007",
            ErrorKind::MemoryTierError => "E008",
            ErrorKind::PurityViolationError => "E009",
            ErrorKind::StackDepthFault => "E010",
            ErrorKind::InvariantViolationError => "E011",
            ErrorKind::CastRequiredError => "E012",
            ErrorKind::ArenaError => "E013",
            ErrorKind::MissingSealErr => "E014",
            ErrorKind::TypeError => "E015",
            ErrorKind::ClearanceError => "E016",
            ErrorKind::VisibilityError => "E017",
            ErrorKind::MathError => "E018",
            ErrorKind::SystemError => "E019",
            ErrorKind::RuntimeError => "E020",
            ErrorKind::BytecodeError => "E021",
            ErrorKind::IoError => "E022",
            ErrorKind::OverflowError => "E023",
            ErrorKind::ArchitectureError => "E024",
            ErrorKind::ConflictingArchitectureError => "E025",
            ErrorKind::UnwrapError => "E026",
            ErrorKind::VersionError => "E027",
            ErrorKind::AccessDenied => "E028",
            ErrorKind::TraitError => "E029",
            ErrorKind::TraitConflict => "E030",
            ErrorKind::MemoryError => "E031",
            ErrorKind::PackageError => "E032",
            ErrorKind::NetworkError => "E033",
            ErrorKind::AudioError => "E034",
            ErrorKind::ArchiveError => "E035",
            ErrorKind::ControlError => "E036",
            ErrorKind::TimeoutError => "E037",
            ErrorKind::FormatError => "E038",
            ErrorKind::RegexError => "E039",
            ErrorKind::DatabaseError => "E040",
            ErrorKind::GuiError => "E041",
            ErrorKind::ArrowError => "E042",
            ErrorKind::UnsupportedError => "E043",
            ErrorKind::Warning => "W001",
        }
    }

    /// Подсказка по умолчанию на русском языке: как исправить ошибку.
    pub fn default_hint(&self) -> &'static str {
        match self {
            ErrorKind::LexError => "Проверьте корректность символов, закрытие кавычек \"...\", тройных кавычек \"\"\"...\"\"\" или комментария note{ ... }note.",
            ErrorKind::ParseError => "Проверьте синтаксис конструкции, парность скобок ({ }, <{ }>, ( ), [ ]) и точку с запятой ';'.",
            ErrorKind::PrologueError => "Добавьте пролог (forge::entry, vault<...>::bind;, #[clearance(...)], #[budget(...)]) или сокращённую точку входа #[entry] seal main().",
            ErrorKind::TerminatorMismatch => "Имя в терминаторе ::end[Имя]; или ::purge[Имя]; должно точно совпадать с именем блока.",
            ErrorKind::MissingCostAnnotation => "Добавьте положительную оценку стоимости ~cost(N) или используйте упрощённый синтаксис v3.4.",
            ErrorKind::BudgetExceededError => "Увеличьте лимит в #[budget(N)] либо оптимизируйте операции и уменьшите шаг/число итераций.",
            ErrorKind::MutabilityError => "Замените <imm> / let на <mut> / let mut либо 'in' на 'ref', если переменную нужно изменять.",
            ErrorKind::MemoryTierError => "Примитивы размещайте в ~mem(stack) или ~mem(arena), а сложные типы (string, array, bytes, map, matrix, rune) — в ~mem(heap) или ~mem(arena).",
            ErrorKind::PurityViolationError => "Укажите [purity: io] для консольного вывода или [purity: sys] для системных вызовов.",
            ErrorKind::StackDepthFault => "Увеличьте предел depth: N в заголовке seal[...] либо устраните бесконечную рекурсию.",
            ErrorKind::InvariantViolationError => "Проверьте условие invariant(...) или prove(...) перед изменением состояния.",
            ErrorKind::CastRequiredError => "Выполните явное приведение типа через cast<ЦелевойТип>(выражение) или 'выражение as ЦелевойТип'.",
            ErrorKind::ArenaError => "Поместите объявление с ~mem(arena) внутрь блока arena_forge имя <{ ... }> ::purge[имя];.",
            ErrorKind::MissingSealErr => "Завершите блок forge_try ... ::fault(...) обязательным терминатором ::seal_err;.",
            ErrorKind::TypeError => "Приведите аргументы, кортежи, операторы и возвращаемые значения к ожидаемым типам.",
            ErrorKind::ClearanceError => "Повысьте #[clearance(user|kernel|root)] в прологе и на функции seal#danger[...], если операция доверенная.",
            ErrorKind::VisibilityError => "Поля locked доступны только внутри своего rune, guarded — также в наследниках; для внешнего доступа используйте open или метод.",
            ErrorKind::MathError => "Проверьте делитель на ноль, область определения функции и размерности матриц/векторов.",
            ErrorKind::SystemError => "Проверьте права доступа, существование пути, поддержку ОС и корректность параметров.",
            ErrorKind::RuntimeError => "Проверьте границы индексов, наличие ключей, дескрипторов и инициализацию объектов.",
            ErrorKind::BytecodeError => "Пересоберите .mlgb файл компилятором malgo-raf --emit=bytecode.",
            ErrorKind::IoError => "Проверьте путь к файлу, права на чтение/запись и наличие свободного места.",
            ErrorKind::OverflowError => "Используйте более широкий тип (например, i64/u64/BigInt) или методы checked_add/wrapping_add.",
            ErrorKind::ArchitectureError => "Выберите универсальную библиотеку Win@1.0 либо библиотеку, соответствующую разрядности ОС.",
            ErrorKind::ConflictingArchitectureError => "Удалите один из конфликтующих модулей Win32@1.0 или Win64@1.0 и оставьте либо один из них, либо Win@1.0.",
            ErrorKind::UnwrapError => "Проверьте значение через is_some()/is_ok() или обработайте с помощью match / unwrap_or() / оператора '?'.",
            ErrorKind::VersionError => "Укажите #[lang(3.4)] или выполните malgo-raf --migrate.",
            ErrorKind::AccessDenied => "Запустите программу от имени администратора (root) и укажите #[clearance(root)] в прологе.",
            ErrorKind::TraitError => "Реализуйте все обязательные методы и ассоциированные константы интерфейса (trait) в блоке impl Trait for Type.",
            ErrorKind::TraitConflict => "Устраните дублирование реализации интерфейса или неоднозначный вызов методом квалификации Type::method.",
            ErrorKind::MemoryError => "Проверьте валидность указателя, границы буфера и отсутствие повторного освобождения памяти в блоке unsafe.",
            ErrorKind::PackageError => "Проверьте mlg.toml, имя/версию пакета и выполните 'malgo-raf pkg install'.",
            ErrorKind::NetworkError => "Проверьте URL, доступность сети, TLS-сертификат, таймаут или формат HTTP/WebSocket-сообщения.",
            ErrorKind::AudioError => "Проверьте путь к аудиофайлу (WAV/MP3/OGG/FLAC), параметры частоты/громкости и наличие аудиоустройства.",
            ErrorKind::ArchiveError => "Проверьте формат архива (ZIP/TAR/TAR.GZ), корректность пароля и безопасность путей без '..'.",
            ErrorKind::ControlError => "Проверьте #[clearance(root)], подтверждение confirm, fail-safe угол экрана (0,0) и доступность adb/окна.",
            ErrorKind::TimeoutError => "Увеличьте таймаут операции или проверьте, не заблокирован ли канал/сокет/процесс.",
            ErrorKind::FormatError => "Проверьте синтаксис JSON/CSV/TOML/INI/XML/YAML или спецификатор форматирования в строке.",
            ErrorKind::RegexError => "Проверьте корректность шаблона регулярного выражения и скобок групп.",
            ErrorKind::DatabaseError => "Проверьте строку подключения, SQL-запрос, таблицу и параметры подготовленного выражения.",
            ErrorKind::GuiError => "Проверьте наличие графического окружения (дисплей), дескриптор окна и типы виджетов.",
            ErrorKind::ArrowError => "Проверьте границы холста Arrow, лимит шагов/операций кадра, цвета и корректность данных графика.",
            ErrorKind::UnsupportedError => "Эта операция недоступна на текущей платформе или в headless-среде.",
            ErrorKind::Warning => "Обратите внимание на предупреждение компилятора для повышения надёжности кода.",
        }
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            ErrorKind::LexError => "LexError",
            ErrorKind::ParseError => "ParseError",
            ErrorKind::PrologueError => "PrologueError",
            ErrorKind::TerminatorMismatch => "TerminatorMismatch",
            ErrorKind::MissingCostAnnotation => "MissingCostAnnotation",
            ErrorKind::BudgetExceededError => "BudgetExceededError",
            ErrorKind::MutabilityError => "MutabilityError",
            ErrorKind::MemoryTierError => "MemoryTierError",
            ErrorKind::PurityViolationError => "PurityViolationError",
            ErrorKind::StackDepthFault => "StackDepthFault",
            ErrorKind::InvariantViolationError => "InvariantViolationError",
            ErrorKind::CastRequiredError => "CastRequiredError",
            ErrorKind::ArenaError => "ArenaError",
            ErrorKind::MissingSealErr => "MissingSealErr",
            ErrorKind::TypeError => "TypeError",
            ErrorKind::ClearanceError => "ClearanceError",
            ErrorKind::VisibilityError => "VisibilityError",
            ErrorKind::MathError => "MathError",
            ErrorKind::SystemError => "SystemError",
            ErrorKind::RuntimeError => "RuntimeError",
            ErrorKind::BytecodeError => "BytecodeError",
            ErrorKind::IoError => "IoError",
            ErrorKind::OverflowError => "OverflowError",
            ErrorKind::ArchitectureError => "ArchitectureError",
            ErrorKind::ConflictingArchitectureError => "ConflictingArchitectureError",
            ErrorKind::UnwrapError => "UnwrapError",
            ErrorKind::VersionError => "VersionError",
            ErrorKind::AccessDenied => "AccessDenied",
            ErrorKind::TraitError => "TraitError",
            ErrorKind::TraitConflict => "TraitConflict",
            ErrorKind::MemoryError => "MemoryError",
            ErrorKind::PackageError => "PackageError",
            ErrorKind::NetworkError => "NetworkError",
            ErrorKind::AudioError => "AudioError",
            ErrorKind::ArchiveError => "ArchiveError",
            ErrorKind::ControlError => "ControlError",
            ErrorKind::TimeoutError => "TimeoutError",
            ErrorKind::FormatError => "FormatError",
            ErrorKind::RegexError => "RegexError",
            ErrorKind::DatabaseError => "DatabaseError",
            ErrorKind::GuiError => "GuiError",
            ErrorKind::ArrowError => "ArrowError",
            ErrorKind::UnsupportedError => "UnsupportedError",
            ErrorKind::Warning => "CompilerWarning",
        };
        write!(f, "{}", name)
    }
}

/// Подробное объяснение кода ошибки для CLI `malgo-raf --explain E0xx`.
pub fn explain_error_code(code: &str) -> Option<&'static str> {
    let norm = code.trim().to_ascii_uppercase();
    match norm.as_str() {
        "E001" => Some("E001 (LexError): Лексическая ошибка. Возникает при незакрытых кавычках, недопустимых символах, неверной escape-последовательности или незакрытом комментарии note{ ... }note."),
        "E002" => Some("E002 (ParseError): Синтаксическая ошибка. Проверьте парность скобок ({}, <{}>, (), []), разделители ';', корректность объявления seal/rune/trait/enum/struct."),
        "E003" => Some("E003 (PrologueError): Ошибка пролога файла. В строгом режиме требуются forge::entry, vault<...>::bind;, #[clearance(...)], #[budget(...)]; в компактном режиме v3.4 достаточно #[entry] seal main()."),
        "E004" => Some("E004 (TerminatorMismatch): Имя в завершителе ::end[Имя]; или ::purge[Имя]; не совпадает с именем открытого блока."),
        "E005" => Some("E005 (MissingCostAnnotation): В строгом режиме переменная/поле не содержит положительной аннотации ~cost(N)."),
        "E006" => Some("E006 (BudgetExceededError): Превышен вычислительный бюджет #[budget(N)]. Увеличьте бюджет или оптимизируйте алгоритм."),
        "E007" => Some("E007 (MutabilityError): Попытка изменить неизменяемую переменную (<imm> / let) или параметр 'in'."),
        "E008" => Some("E008 (MemoryTierError): Недопустимый уровень памяти ~mem(...) для данного типа данных (примитивы — stack/arena, составные типы — heap/arena)."),
        "E009" => Some("E009 (PurityViolationError): Вызов операции ввода-вывода или системной функции внутри seal без соответствующего [purity: io] / [purity: sys]."),
        "E010" => Some("E010 (StackDepthFault): Превышена максимальная глубина вызовов/рекурсии (depth: N)."),
        "E011" => Some("E011 (InvariantViolationError): Нарушен инвариант или контракт prove/invariant во время выполнения."),
        "E012" => Some("E012 (CastRequiredError): Требуется явное приведение типа через cast<T>(x) или 'x as T'."),
        "E013" => Some("E013 (ArenaError): Использование ~mem(arena) вне блока arena_forge или попытка вернуть ссылку из очищенной арены."),
        "E014" => Some("E014 (MissingSealErr): Блок обработки ошибок forge_try должен заканчиваться ::seal_err;."),
        "E015" => Some("E015 (TypeError): Несовместимые типы в выражении, вызове seal, присваивании или сопоставлении с образцом."),
        "E016" => Some("E016 (ClearanceError): Недостаточный уровень допуска #[clearance(user|kernel|root)] для вызова опасного модуля (Net, Process, OS, Control, Mem)."),
        "E017" => Some("E017 (VisibilityError): Нарушение инкапсуляции (обращение к locked-полю снаружи rune или guarded-полю вне иерархии)."),
        "E018" => Some("E018 (MathError): Математическая ошибка (деление на ноль, логарифм/корень из недопустимого числа, несовпадение размеров матриц)."),
        "E019" => Some("E019 (SystemError): Ошибка подсистемы ОС или отсутствие аппаратной/графической поддержки (например, отсутствие дисплея или аудиоустройства)."),
        "E020" => Some("E020 (RuntimeError): Общая ошибка времени выполнения (выход за границы индекса, неизвестный метод, закрытый дескриптор)."),
        "E021" => Some("E021 (BytecodeError): Некорректный или устаревший файл байткода .mlgb."),
        "E022" => Some("E022 (IoError): Ошибка файлового ввода-вывода (файл не найден, нет прав, путь обхода '..')."),
        "E023" => Some("E023 (OverflowError): Целочисленное переполнение или выход значения за пределы целевого типа."),
        "E024" => Some("E024 (ArchitectureError): Выбранная библиотека (Win32/Win64) не соответствует архитектуре запуска."),
        "E025" => Some("E025 (ConflictingArchitectureError): Одновременный импорт взаимоисключающих модулей Win32 и Win64."),
        "E026" => Some("E026 (UnwrapError): Вызов unwrap() на None или Err(...). Используйте match, unwrap_or или '?'. "),
        "E027" => Some("E027 (VersionError): Несовместимая директива #[lang(...)]. Актуальная версия Malgorath — 3.4."),
        "E028" => Some("E028 (AccessDenied): Операция отклонена системой (недостаточно прав ОС/администратора или нарушена политика безопасности)."),
        "E029" => Some("E029 (TraitError): Нарушение контракта интерфейса (trait): не реализован обязательный метод, константа или ограничение where."),
        "E030" => Some("E030 (TraitConflict): Конфликт или дублирование реализаций одного trait для типа."),
        "E031" => Some("E031 (MemoryError): Ошибка ручного управления памятью в unsafe-блоке (двойное освобождение, выход за буфер, нулевой указатель)."),
        "E032" => Some("E032 (PackageError): Ошибка менеджера пакетов (некорректный mlg.toml, конфликт версий semver, несовпадение SHA-256 в mlg.lock)."),
        "E033" => Some("E033 (NetworkError): Сетевая ошибка (DNS, TCP/TLS, HTTP, WebSocket, SMTP или отклонённый сервер)."),
        "E034" => Some("E034 (AudioError): Ошибка аудиодвижка (формат файла, синтез, микшер или отсутствие устройства вывода)."),
        "E035" => Some("E035 (ArchiveError): Ошибка архивации (ZIP/TAR/GZ, неверный пароль или небезопасный путь при распаковке)."),
        "E036" => Some("E036 (ControlError): Ошибка модуля автоматизации OS/Control (требуется #[clearance(root)], confirm, либо сработал fail-safe в углу (0,0))."),
        "E037" => Some("E037 (TimeoutError): Превышено время ожидания операции (сеть, процесс, канал или блокировка)."),
        "E038" => Some("E038 (FormatError): Ошибка разбора или сериализации данных (JSON, CSV, TOML, INI, XML, YAML) или строки интерполяции."),
        "E039" => Some("E039 (RegexError): Синтаксическая ошибка в регулярном выражении."),
        "E040" => Some("E040 (DatabaseError): Ошибка встроенной базы данных SQLite/Db (синтаксис SQL, ограничения, миграции)."),
        "E041" => Some("E041 (GuiError): Ошибка графического интерфейса (отсутствует дисплей в headless-среде, неверный handle окна/виджета)."),
        "E042" => Some("E042 (ArrowError): Ошибка графики Arrow (превышен лимит шагов/операций кадра, неверные координаты, цвет или экспорт)."),
        "E043" => Some("E043 (UnsupportedError): Функция не реализована на текущей ОС или в текущем режиме запуска."),
        "W001" => Some("W001 (CompilerWarning): Предупреждение компилятора (устаревшая версия #[lang(...)], неиспользуемая переменная, небезопасный параметр вроде insecure TLS)."),
        _ => None,
    }
}

/// Расстояние Левенштейна между двумя строками (по символам Unicode).
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let n = a_chars.len();
    let m = b_chars.len();
    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut curr = vec![0usize; m + 1];
    for (i, &ac) in a_chars.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in b_chars.iter().enumerate() {
            let cost = usize::from(ac != bc);
            curr[j + 1] = (prev[j + 1] + 1)
                .min(curr[j] + 1)
                .min(prev[j] + cost);
        }
        prev.copy_from_slice(&curr);
    }
    prev[m]
}

/// Подбирает ближайшее похожее имя для подсказки «Вы имели в виду ...?».
pub fn suggest_similar<'a>(
    target: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<String> {
    if target.is_empty() {
        return None;
    }
    let max_dist = match target.chars().count() {
        0..=2 => 1,
        3..=5 => 2,
        _ => 3,
    };
    let target_lower = target.to_lowercase();
    let mut best: Option<(usize, String)> = None;
    for cand in candidates {
        if cand == target {
            continue;
        }
        let dist = levenshtein(&target_lower, &cand.to_lowercase());
        if dist <= max_dist {
            let replace = match &best {
                None => true,
                Some((best_d, _)) => dist < *best_d,
            };
            if replace {
                best = Some((dist, cand.to_string()));
            }
        }
    }
    best.map(|(_, s)| s)
}

/// Структурированная диагностика компилятора и виртуальной машины Malgorath v3.4.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: String,
    pub kind: ErrorKind,
    pub severity: Severity,
    pub message: String,
    pub hint: Option<String>,
    pub span: Span,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub stack_trace: Vec<StackFrame>,
}

impl Diagnostic {
    pub fn error(kind: ErrorKind, message: impl Into<String>, span: Span) -> Self {
        Self {
            code: kind.default_code().to_string(),
            kind,
            severity: Severity::Error,
            message: message.into(),
            hint: Some(kind.default_hint().to_string()),
            span,
            file: None,
            stack_trace: Vec::new(),
        }
    }

    pub fn error_with_details(
        code: impl Into<String>,
        kind: ErrorKind,
        message: impl Into<String>,
        hint: impl Into<String>,
        span: Span,
    ) -> Self {
        Self {
            code: code.into(),
            kind,
            severity: Severity::Error,
            message: message.into(),
            hint: Some(hint.into()),
            span,
            file: None,
            stack_trace: Vec::new(),
        }
    }

    pub fn warning(message: impl Into<String>, span: Span) -> Self {
        Self {
            code: ErrorKind::Warning.default_code().to_string(),
            kind: ErrorKind::Warning,
            severity: Severity::Warning,
            message: message.into(),
            hint: None,
            span,
            file: None,
            stack_trace: Vec::new(),
        }
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = code.into();
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn with_file(mut self, file: impl Into<String>) -> Self {
        self.file = Some(file.into());
        self
    }

    pub fn with_stack_trace(mut self, frames: Vec<StackFrame>) -> Self {
        self.stack_trace = frames;
        self
    }

    pub fn push_frame(&mut self, frame: StackFrame) {
        self.stack_trace.push(frame);
    }

    /// Форматирует диагностику с файлом, фрагментом исходного кода, стеком вызовов и подсказкой на русском.
    pub fn format_with_source(&self, source: &str) -> String {
        let level = match self.severity {
            Severity::Error => "ошибка",
            Severity::Warning => "предупреждение",
        };
        let loc = if let Some(ref file) = self.file {
            format!(
                "в файле '{}', строке {}, столбце {}",
                file, self.span.line, self.span.column
            )
        } else {
            format!(
                "в строке {}, столбце {}",
                self.span.line, self.span.column
            )
        };
        let mut out = format!("{}[{}][{}] {}: {}", level, self.code, self.kind, loc, self.message);
        if let Some(src_line) = source.lines().nth(self.span.line.saturating_sub(1)) {
            let line_no = self.span.line.to_string();
            let pad = " ".repeat(line_no.len());
            let col_offset = self.span.column.saturating_sub(1);
            let underline_len = self.span.length.max(1);
            let spaces = " ".repeat(col_offset);
            let carets = "^".repeat(underline_len);
            out.push_str(&format!(
                "\n  {} |\n  {} | {}\n  {} | {}{}",
                pad, line_no, src_line, pad, spaces, carets
            ));
        }
        if !self.stack_trace.is_empty() {
            out.push_str("\n  Стек вызовов:");
            for (idx, frame) in self.stack_trace.iter().enumerate() {
                let file_part = frame.file.as_deref().unwrap_or("<текущий модуль>");
                out.push_str(&format!(
                    "\n    #{}: в seal {} ({}:{}:{})",
                    idx, frame.function, file_part, frame.line, frame.column
                ));
            }
        }
        if let Some(ref hint) = self.hint {
            out.push_str(&format!("\n  как исправить: {}", hint));
        }
        out
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let level = match self.severity {
            Severity::Error => "ошибка",
            Severity::Warning => "предупреждение",
        };
        if let Some(ref file) = self.file {
            write!(
                f,
                "{}[{}][{}] в файле '{}', строке {}, столбце {}: {}",
                level, self.code, self.kind, file, self.span.line, self.span.column, self.message
            )?;
        } else {
            write!(
                f,
                "{}[{}][{}] в строке {}, столбце {}: {}",
                level, self.code, self.kind, self.span.line, self.span.column, self.message
            )?;
        }
        if !self.stack_trace.is_empty() {
            write!(f, "\n  Стек вызовов:")?;
            for (idx, frame) in self.stack_trace.iter().enumerate() {
                let file_part = frame.file.as_deref().unwrap_or("<текущий модуль>");
                write!(
                    f,
                    "\n    #{}: в seal {} ({}:{}:{})",
                    idx, frame.function, file_part, frame.line, frame.column
                )?;
            }
        }
        if let Some(ref hint) = self.hint {
            write!(f, "\n  как исправить: {}", hint)?;
        }
        Ok(())
    }
}

pub type MlgResult<T> = Result<T, Diagnostic>;
