use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};

/// Запись документирующего комментария `///`, привязанная к строке в исходнике.
#[derive(Debug, Clone)]
pub struct DocCommentLine {
    pub line: usize,
    pub text: String,
}

/// Все виды лексем (токенов) языка Malgorath v3.3.
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Ключевые слова
    Forge,
    Vault,
    Rune,
    Struct,
    Enum,
    Const,
    Include,
    As,
    Defer,
    Unsafe,
    Label,
    Open,
    Locked,
    Guarded,
    Inherits,
    Seal,
    SealReturn,
    Return,
    Branch,
    Otherwise,
    If,
    Else,
    Loopforge,
    While,
    For,
    Loop,
    BreakForge,
    Break,
    ContinueForge,
    Continue,
    Match,
    Case,
    ForgeTry,
    RaiseFault,
    ArenaForge,
    Cast,
    Invariant,
    Prove,
    InMode,
    RefMode,
    OwnMode,
    Imm,
    Mut,
    SelfKw,
    True,
    False,

    // Идентификаторы и литералы
    Ident(String),
    IntLit(i64),
    FloatLit { value: f64, raw: String },
    CharLit(char),
    StringLit(String),

    // Многосимвольные лексемы Malgorath
    DoubleColon, // ::
    Assign,      // :=
    Eq,          // = (только внутри enum { ... } для дискриминантов)
    MethodArrow, // ->>
    PipeArrow,   // |>
    FatArrow,    // =>
    Ellipsis,    // ...
    DotDotEq,    // ..=
    DotDot,      // ..
    TildeCost,   // ~cost
    TildeMem,    // ~mem
    Tilde,       // ~ (побитовое НЕ)
    AttrOpen,    // #[
    MapOpen,     // #{
    SealOpen,    // <{
    SealClose,   // }>

    // Сравнение, логика и побитовые операции
    EqEq,   // ==
    BangEq, // !=
    Le,     // <=
    Ge,     // >=
    AndAnd, // &&
    OrOr,   // ||
    Shl,    // <<
    Shr,    // >>
    Amp,    // &
    Pipe,   // |
    Caret,  // ^

    // Односимвольная пунктуация и операторы
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Bang,
    Question,
    Lt,
    Gt,
    Colon,
    Semicolon,
    Comma,
    Dot,
    At,
    Hash,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,

    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Разбирает исходный текст `.mlg` на поток токенов.
pub fn tokenize(source: &str) -> MlgResult<Vec<Token>> {
    let (tokens, _) = tokenize_with_docs(source)?;
    Ok(tokens)
}

/// Разбирает исходный текст `.mlg` на поток токенов и документирующие комментарии `///`.
pub fn tokenize_with_docs(source: &str) -> MlgResult<(Vec<Token>, Vec<DocCommentLine>)> {
    let chars: Vec<char> = source.chars().collect();
    let len = chars.len();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut col = 1usize;
    let mut tokens = Vec::new();
    let mut docs = Vec::new();

    let mut in_enum_header = false;
    let mut enum_brace_depth = 0usize;

    while i < len {
        let ch = chars[i];

        if ch.is_whitespace() {
            if ch == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
            i += 1;
            continue;
        }

        // Однострочный комментарий // и документирующий ///
        if ch == '/' && i + 1 < len && chars[i + 1] == '/' {
            let is_doc = i + 2 < len && chars[i + 2] == '/';
            let comment_line = line;
            if is_doc {
                i += 3;
                col += 3;
                let mut text = String::new();
                while i < len && chars[i] != '\n' {
                    text.push(chars[i]);
                    i += 1;
                    col += 1;
                }
                docs.push(DocCommentLine {
                    line: comment_line,
                    text: text.trim().to_string(),
                });
            } else {
                while i < len && chars[i] != '\n' {
                    i += 1;
                    col += 1;
                }
            }
            continue;
        }

        // Запрет C-стиля /* ... */ с подсказкой про note{ ... }note
        if ch == '/' && i + 1 < len && chars[i + 1] == '*' {
            return Err(Diagnostic::error_with_details(
                "E001",
                ErrorKind::LexError,
                "Неожиданный комментарий '/*' - в Malgorath используется 'note{ ... }note'",
                "Замените '/* ... */' на 'note{ ... }note' или однострочный комментарий '//'.",
                Span::new(line, col, 2),
            ));
        }

        // Блочный комментарий note{ ... }note (поддерживает вложенность)
        if starts_with_keyword(&chars, i, "note{") {
            let start_line = line;
            let start_col = col;
            i += 5;
            col += 5;
            let mut depth = 1usize;
            while i < len && depth > 0 {
                if starts_with_keyword(&chars, i, "note{") {
                    depth += 1;
                    i += 5;
                    col += 5;
                } else if starts_with_keyword(&chars, i, "}note") {
                    depth -= 1;
                    i += 5;
                    col += 5;
                } else {
                    if chars[i] == '\n' {
                        line += 1;
                        col = 1;
                    } else {
                        col += 1;
                    }
                    i += 1;
                }
            }
            if depth > 0 {
                return Err(Diagnostic::error_with_details(
                    "E001",
                    ErrorKind::LexError,
                    "Незакрытый блочный комментарий 'note{'",
                    "Добавьте закрывающий маркер '}note'.",
                    Span::new(start_line, start_col, 5),
                ));
            }
            continue;
        }

        let start_line = line;
        let start_col = col;

        // Строковый литерал "..."
        if ch == '"' {
            i += 1;
            col += 1;
            let mut s = String::new();
            let mut closed = false;
            while i < len {
                let c = chars[i];
                if c == '"' {
                    i += 1;
                    col += 1;
                    closed = true;
                    break;
                } else if c == '\\' {
                    i += 1;
                    col += 1;
                    if i >= len {
                        break;
                    }
                    match chars[i] {
                        'n' => s.push('\n'),
                        'r' => s.push('\r'),
                        't' => s.push('\t'),
                        '0' => s.push('\0'),
                        '\\' => s.push('\\'),
                        '"' => s.push('"'),
                        'x' if i + 2 < len => {
                            let h1 = chars[i + 1];
                            let h2 = chars[i + 2];
                            let hex: String = [h1, h2].iter().collect();
                            if let Ok(byte_val) = u8::from_str_radix(&hex, 16) {
                                s.push(byte_val as char);
                                i += 2;
                                col += 2;
                            } else {
                                s.push('\\');
                                s.push('x');
                            }
                        }
                        other => {
                            s.push('\\');
                            s.push(other);
                        }
                    }
                    i += 1;
                    col += 1;
                } else if c == '\n' {
                    return Err(Diagnostic::error_with_details(
                        "E001",
                        ErrorKind::LexError,
                        "Незакрытый строковый литерал перед переносом строки",
                        "Закройте строку символом '\"' или используйте '\\n' для переноса.",
                        Span::new(start_line, start_col, 1),
                    ));
                } else {
                    s.push(c);
                    i += 1;
                    col += 1;
                }
            }
            if !closed {
                return Err(Diagnostic::error_with_details(
                    "E001",
                    ErrorKind::LexError,
                    "Незакрытый строковый литерал",
                    "Добавьте закрывающую кавычку '\"' в конце строки.",
                    Span::new(start_line, start_col, 1),
                ));
            }
            tokens.push(Token {
                kind: TokenKind::StringLit(s),
                span: Span::new(start_line, start_col, col.saturating_sub(start_col)),
            });
            continue;
        }

        // Символьный литерал 'a'
        if ch == '\'' {
            i += 1;
            col += 1;
            if i >= len {
                return Err(Diagnostic::error_with_details(
                    "E001",
                    ErrorKind::LexError,
                    "Незакрытый символьный литерал",
                    "Укажите символ и закройте одинарной кавычкой, например 'a'.",
                    Span::new(start_line, start_col, 1),
                ));
            }
            let val = if chars[i] == '\\' {
                i += 1;
                col += 1;
                if i >= len {
                    return Err(Diagnostic::error(
                        ErrorKind::LexError,
                        "Незавершённая escape-последовательность в символьном литерале",
                        Span::new(start_line, start_col, 2),
                    ));
                }
                let escaped = match chars[i] {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    '0' => '\0',
                    '\\' => '\\',
                    '\'' => '\'',
                    other => other,
                };
                i += 1;
                col += 1;
                escaped
            } else {
                let c = chars[i];
                i += 1;
                col += 1;
                c
            };
            if i >= len || chars[i] != '\'' {
                return Err(Diagnostic::error_with_details(
                    "E001",
                    ErrorKind::LexError,
                    "Ожидалась закрывающая одинарная кавычка '\'' в символьном литерале",
                    "Символьный литерал char содержит ровно один символ, например 'Z' или '\\n'.",
                    Span::new(start_line, start_col, col.saturating_sub(start_col)),
                ));
            }
            i += 1;
            col += 1;
            tokens.push(Token {
                kind: TokenKind::CharLit(val),
                span: Span::new(start_line, start_col, col.saturating_sub(start_col)),
            });
            continue;
        }

        // Числовые литералы (0x..., 0b..., целые и с плавающей точкой)
        if ch.is_ascii_digit() {
            if ch == '0' && i + 1 < len && (chars[i + 1] == 'x' || chars[i + 1] == 'X') {
                i += 2;
                col += 2;
                let mut hex_str = String::new();
                while i < len && (chars[i].is_ascii_hexdigit() || chars[i] == '_') {
                    if chars[i] != '_' {
                        hex_str.push(chars[i]);
                    }
                    i += 1;
                    col += 1;
                }
                if hex_str.is_empty() {
                    return Err(Diagnostic::error(
                        ErrorKind::LexError,
                        "Некорректный шестнадцатеричный литерал",
                        Span::new(start_line, start_col, 2),
                    ));
                }
                let val = i64::from_str_radix(&hex_str, 16).map_err(|_| {
                    Diagnostic::error(
                        ErrorKind::LexError,
                        "Шестнадцатеричный литерал выходит за пределы 64 бит",
                        Span::new(start_line, start_col, hex_str.len() + 2),
                    )
                })?;
                tokens.push(Token {
                    kind: TokenKind::IntLit(val),
                    span: Span::new(start_line, start_col, col.saturating_sub(start_col)),
                });
                continue;
            }

            if ch == '0' && i + 1 < len && (chars[i + 1] == 'b' || chars[i + 1] == 'B') {
                i += 2;
                col += 2;
                let mut bin_str = String::new();
                while i < len && (chars[i] == '0' || chars[i] == '1' || chars[i] == '_') {
                    if chars[i] != '_' {
                        bin_str.push(chars[i]);
                    }
                    i += 1;
                    col += 1;
                }
                if bin_str.is_empty() {
                    return Err(Diagnostic::error(
                        ErrorKind::LexError,
                        "Некорректный двоичный литерал",
                        Span::new(start_line, start_col, 2),
                    ));
                }
                let val = i64::from_str_radix(&bin_str, 2).map_err(|_| {
                    Diagnostic::error(
                        ErrorKind::LexError,
                        "Двоичный литерал выходит за пределы 64 бит",
                        Span::new(start_line, start_col, bin_str.len() + 2),
                    )
                })?;
                tokens.push(Token {
                    kind: TokenKind::IntLit(val),
                    span: Span::new(start_line, start_col, col.saturating_sub(start_col)),
                });
                continue;
            }

            let mut num_str = String::new();
            let mut is_float = false;
            while i < len && (chars[i].is_ascii_digit() || chars[i] == '_') {
                if chars[i] != '_' {
                    num_str.push(chars[i]);
                }
                i += 1;
                col += 1;
            }
            if i < len && chars[i] == '.' && i + 1 < len && chars[i + 1].is_ascii_digit() {
                is_float = true;
                num_str.push('.');
                i += 1;
                col += 1;
                while i < len && (chars[i].is_ascii_digit() || chars[i] == '_') {
                    if chars[i] != '_' {
                        num_str.push(chars[i]);
                    }
                    i += 1;
                    col += 1;
                }
            }
            if i < len && (chars[i] == 'e' || chars[i] == 'E') {
                is_float = true;
                num_str.push(chars[i]);
                i += 1;
                col += 1;
                if i < len && (chars[i] == '+' || chars[i] == '-') {
                    num_str.push(chars[i]);
                    i += 1;
                    col += 1;
                }
                while i < len && chars[i].is_ascii_digit() {
                    num_str.push(chars[i]);
                    i += 1;
                    col += 1;
                }
            }
            let tok_len = col.saturating_sub(start_col);
            if is_float {
                let val = num_str.parse::<f64>().map_err(|_| {
                    Diagnostic::error(
                        ErrorKind::LexError,
                        format!("Некорректное число с плавающей точкой '{}'", num_str),
                        Span::new(start_line, start_col, tok_len),
                    )
                })?;
                tokens.push(Token {
                    kind: TokenKind::FloatLit {
                        value: val,
                        raw: num_str,
                    },
                    span: Span::new(start_line, start_col, tok_len),
                });
            } else {
                let val = num_str.parse::<i64>().map_err(|_| {
                    Diagnostic::error(
                        ErrorKind::LexError,
                        format!("Некорректный целочисленный литерал '{}'", num_str),
                        Span::new(start_line, start_col, tok_len),
                    )
                })?;
                tokens.push(Token {
                    kind: TokenKind::IntLit(val),
                    span: Span::new(start_line, start_col, tok_len),
                });
            }
            continue;
        }

        // Идентификаторы и ключевые слова
        if ch.is_ascii_alphabetic() || ch == '_' {
            let mut ident = String::new();
            while i < len && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                ident.push(chars[i]);
                i += 1;
                col += 1;
            }
            let tok_len = ident.len();
            let kind = match ident.as_str() {
                "forge" => TokenKind::Forge,
                "vault" => TokenKind::Vault,
                "rune" => TokenKind::Rune,
                "struct" => TokenKind::Struct,
                "enum" => {
                    in_enum_header = true;
                    TokenKind::Enum
                }
                "const" => TokenKind::Const,
                "include" => TokenKind::Include,
                "as" => TokenKind::As,
                "defer" => TokenKind::Defer,
                "unsafe" => TokenKind::Unsafe,
                "label" => TokenKind::Label,
                "open" => TokenKind::Open,
                "locked" => TokenKind::Locked,
                "guarded" => TokenKind::Guarded,
                "inherits" => TokenKind::Inherits,
                "seal" => TokenKind::Seal,
                "seal_return" => TokenKind::SealReturn,
                "return" => TokenKind::Return,
                "branch" => TokenKind::Branch,
                "otherwise" => TokenKind::Otherwise,
                "if" => TokenKind::If,
                "else" => TokenKind::Else,
                "loopforge" => TokenKind::Loopforge,
                "while" => TokenKind::While,
                "for" => TokenKind::For,
                "loop" => TokenKind::Loop,
                "break_forge" => TokenKind::BreakForge,
                "break" => TokenKind::Break,
                "continue_forge" => TokenKind::ContinueForge,
                "continue" => TokenKind::Continue,
                "match" => TokenKind::Match,
                "case" => TokenKind::Case,
                "forge_try" => TokenKind::ForgeTry,
                "raise_fault" => TokenKind::RaiseFault,
                "arena_forge" => TokenKind::ArenaForge,
                "cast" => TokenKind::Cast,
                "invariant" => TokenKind::Invariant,
                "prove" => TokenKind::Prove,
                "in" => TokenKind::InMode,
                "ref" => TokenKind::RefMode,
                "own" => TokenKind::OwnMode,
                "imm" => TokenKind::Imm,
                "mut" => TokenKind::Mut,
                "self" => TokenKind::SelfKw,
                "true" => TokenKind::True,
                "false" => TokenKind::False,
                _ => TokenKind::Ident(ident),
            };
            tokens.push(Token {
                kind,
                span: Span::new(start_line, start_col, tok_len),
            });
            continue;
        }

        // Трёхсимвольный оператор ->>
        if ch == '-' && i + 2 < len && chars[i + 1] == '>' && chars[i + 2] == '>' {
            tokens.push(Token {
                kind: TokenKind::MethodArrow,
                span: Span::new(start_line, start_col, 3),
            });
            i += 3;
            col += 3;
            continue;
        }

        // Вариативный префикс ...
        if ch == '.' && i + 2 < len && chars[i + 1] == '.' && chars[i + 2] == '.' {
            tokens.push(Token {
                kind: TokenKind::Ellipsis,
                span: Span::new(start_line, start_col, 3),
            });
            i += 3;
            col += 3;
            continue;
        }

        // Включённый диапазон ..=
        if ch == '.' && i + 2 < len && chars[i + 1] == '.' && chars[i + 2] == '=' {
            tokens.push(Token {
                kind: TokenKind::DotDotEq,
                span: Span::new(start_line, start_col, 3),
            });
            i += 3;
            col += 3;
            continue;
        }

        // Конвейер |>
        if ch == '|' && i + 1 < len && chars[i + 1] == '>' {
            tokens.push(Token {
                kind: TokenKind::PipeArrow,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        // Стрелка match / lambda =>
        if ch == '=' && i + 1 < len && chars[i + 1] == '>' {
            tokens.push(Token {
                kind: TokenKind::FatArrow,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        // Диапазон ..
        if ch == '.' && i + 1 < len && chars[i + 1] == '.' {
            tokens.push(Token {
                kind: TokenKind::DotDot,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        // Аннотации ~cost, ~mem и побитовое НЕ ~
        if ch == '~' {
            if starts_with_word(&chars, i + 1, "cost") {
                tokens.push(Token {
                    kind: TokenKind::TildeCost,
                    span: Span::new(start_line, start_col, 5),
                });
                i += 5;
                col += 5;
                continue;
            }
            if starts_with_word(&chars, i + 1, "mem") {
                tokens.push(Token {
                    kind: TokenKind::TildeMem,
                    span: Span::new(start_line, start_col, 4),
                });
                i += 4;
                col += 4;
                continue;
            }
            tokens.push(Token {
                kind: TokenKind::Tilde,
                span: Span::new(start_line, start_col, 1),
            });
            i += 1;
            col += 1;
            continue;
        }

        if ch == ':' && i + 1 < len && chars[i + 1] == ':' {
            tokens.push(Token {
                kind: TokenKind::DoubleColon,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == ':' && i + 1 < len && chars[i + 1] == '=' {
            tokens.push(Token {
                kind: TokenKind::Assign,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == '#' && i + 1 < len && chars[i + 1] == '[' {
            tokens.push(Token {
                kind: TokenKind::AttrOpen,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == '#' && i + 1 < len && chars[i + 1] == '{' {
            tokens.push(Token {
                kind: TokenKind::MapOpen,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == '<' && i + 1 < len && chars[i + 1] == '{' {
            if in_enum_header {
                in_enum_header = false;
                enum_brace_depth = 1;
            } else if enum_brace_depth > 0 {
                enum_brace_depth += 1;
            }
            tokens.push(Token {
                kind: TokenKind::SealOpen,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == '}' && i + 1 < len && chars[i + 1] == '>' {
            if enum_brace_depth > 0 {
                enum_brace_depth -= 1;
            }
            tokens.push(Token {
                kind: TokenKind::SealClose,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == '<' && i + 1 < len && chars[i + 1] == '<' {
            tokens.push(Token {
                kind: TokenKind::Shl,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == '>' && i + 1 < len && chars[i + 1] == '>' {
            tokens.push(Token {
                kind: TokenKind::Shr,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == '=' && i + 1 < len && chars[i + 1] == '=' {
            tokens.push(Token {
                kind: TokenKind::EqEq,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == '=' {
            if enum_brace_depth > 0 {
                tokens.push(Token {
                    kind: TokenKind::Eq,
                    span: Span::new(start_line, start_col, 1),
                });
                i += 1;
                col += 1;
                continue;
            }
            return Err(Diagnostic::error_with_details(
                "E001",
                ErrorKind::LexError,
                "Неожиданный '=' - в Malgorath присваивание пишется как ':=', а сравнение как '=='",
                "Замените '=' на ':=' для присваивания или на '==' для проверки равенства (знак '=' допустим только в дискриминантах enum).",
                Span::new(start_line, start_col, 1),
            ));
        }

        if ch == '!' && i + 1 < len && chars[i + 1] == '=' {
            tokens.push(Token {
                kind: TokenKind::BangEq,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == '<' && i + 1 < len && chars[i + 1] == '=' {
            tokens.push(Token {
                kind: TokenKind::Le,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == '>' && i + 1 < len && chars[i + 1] == '=' {
            tokens.push(Token {
                kind: TokenKind::Ge,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == '&' && i + 1 < len && chars[i + 1] == '&' {
            tokens.push(Token {
                kind: TokenKind::AndAnd,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == '|' && i + 1 < len && chars[i + 1] == '|' {
            tokens.push(Token {
                kind: TokenKind::OrOr,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
            continue;
        }

        if ch == '{' {
            if in_enum_header {
                in_enum_header = false;
                enum_brace_depth = 1;
            } else if enum_brace_depth > 0 {
                enum_brace_depth += 1;
            }
        } else if ch == '}' && enum_brace_depth > 0 {
            enum_brace_depth -= 1;
        } else if ch == ';' && in_enum_header {
            in_enum_header = false;
        }

        let single = match ch {
            '+' => Some(TokenKind::Plus),
            '-' => Some(TokenKind::Minus),
            '*' => Some(TokenKind::Star),
            '/' => Some(TokenKind::Slash),
            '%' => Some(TokenKind::Percent),
            '!' => Some(TokenKind::Bang),
            '?' => Some(TokenKind::Question),
            '<' => Some(TokenKind::Lt),
            '>' => Some(TokenKind::Gt),
            '&' => Some(TokenKind::Amp),
            '|' => Some(TokenKind::Pipe),
            '^' => Some(TokenKind::Caret),
            ':' => Some(TokenKind::Colon),
            ';' => Some(TokenKind::Semicolon),
            ',' => Some(TokenKind::Comma),
            '.' => Some(TokenKind::Dot),
            '@' => Some(TokenKind::At),
            '#' => Some(TokenKind::Hash),
            '(' => Some(TokenKind::LParen),
            ')' => Some(TokenKind::RParen),
            '{' => Some(TokenKind::LBrace),
            '}' => Some(TokenKind::RBrace),
            '[' => Some(TokenKind::LBracket),
            ']' => Some(TokenKind::RBracket),
            _ => None,
        };

        if let Some(kind) = single {
            tokens.push(Token {
                kind,
                span: Span::new(start_line, start_col, 1),
            });
            i += 1;
            col += 1;
        } else {
            return Err(Diagnostic::error_with_details(
                "E001",
                ErrorKind::LexError,
                format!("Недопустимый символ '{}'", ch),
                "Удалите посторонний символ или перенесите текст внутрь строки или комментария.",
                Span::new(start_line, start_col, 1),
            ));
        }
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(line, col, 1),
    });
    Ok((tokens, docs))
}

fn starts_with_keyword(chars: &[char], idx: usize, pat: &str) -> bool {
    let pat_chars: Vec<char> = pat.chars().collect();
    if idx + pat_chars.len() > chars.len() {
        return false;
    }
    for (k, pc) in pat_chars.iter().enumerate() {
        if chars[idx + k] != *pc {
            return false;
        }
    }
    true
}

fn starts_with_word(chars: &[char], idx: usize, word: &str) -> bool {
    if !starts_with_keyword(chars, idx, word) {
        return false;
    }
    let after = idx + word.len();
    !(after < chars.len() && (chars[after].is_ascii_alphanumeric() || chars[after] == '_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dot_float_and_slice_tokens() {
        let toks = tokenize("obj.set(3.14); arr[0..2];").unwrap();
        let kinds: Vec<&TokenKind> = toks.iter().map(|t| &t.kind).collect();
        assert!(matches!(kinds[0], TokenKind::Ident(s) if s == "obj"));
        assert_eq!(kinds[1], &TokenKind::Dot);
        assert!(matches!(kinds[2], TokenKind::Ident(s) if s == "set"));
        assert!(matches!(kinds[4], TokenKind::FloatLit { .. }));
        assert!(kinds.contains(&&TokenKind::DotDot));
    }

    #[test]
    fn test_equals_rejected_with_ru_hint() {
        let err = tokenize("x = 1;").unwrap_err();
        assert_eq!(err.code, "E001");
        assert!(err.message.contains(":="));
    }

    #[test]
    fn test_enum_discriminant_equals_and_bitwise_tilde_allowed() {
        let toks = tokenize("enum Code { Ok = 200 } ~x;").unwrap();
        assert!(toks.iter().any(|t| t.kind == TokenKind::Eq));
        assert!(toks.iter().any(|t| t.kind == TokenKind::Tilde));
    }
}
