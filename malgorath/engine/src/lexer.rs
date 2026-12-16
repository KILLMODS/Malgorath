use crate::error::{Diagnostic, ErrorKind, MlgResult, Span};

/// Запись документирующего комментария `///`, привязанная к строке в исходнике.
#[derive(Debug, Clone)]
pub struct DocCommentLine {
    pub line: usize,
    pub text: String,
}

/// Сегмент лексически разобранной интерполированной строки `"Привет, {name:s}!"`.
#[derive(Debug, Clone, PartialEq)]
pub enum InterpLexSegment {
    Literal(String),
    Expr {
        raw_expr: String,
        format_spec: Option<String>,
        line: usize,
        col: usize,
    },
}

/// Все виды лексем (токенов) языка Malgorath v3.4.
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Ключевые слова
    Forge,
    Vault,
    Rune,
    Struct,
    Enum,
    Trait,
    Impl,
    Where,
    Dyn,
    Type,
    Namespace,
    Use,
    Pkg,
    Static,
    Move,
    Let,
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
    InterpString(Vec<InterpLexSegment>),

    // Многосимвольные лексемы Malgorath
    DoubleColon, // ::
    Assign,      // :=
    Eq,          // = (только внутри enum { ... } или let x = ...)
    MethodArrow, // ->>
    Arrow,       // ->
    PipeArrow,   // |>
    FatArrow,    // =>
    Ellipsis,    // ...
    DotDotEq,    // ..=
    DotDot,      // ..
    TildeCost,   // ~cost
    TildeMem,    // ~mem
    Tilde,       // ~ (побитовое НЕ или модификатор)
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

        // Сырые строки: r"""...""" и r"..."
        if ch == 'r' && i + 1 < len && chars[i + 1] == '"' {
            let is_triple = i + 3 < len && chars[i + 2] == '"' && chars[i + 3] == '"';
            if is_triple {
                i += 4;
                col += 4;
                let mut raw = String::new();
                let mut closed = false;
                while i < len {
                    if i + 2 < len && chars[i] == '"' && chars[i + 1] == '"' && chars[i + 2] == '"'
                    {
                        i += 3;
                        col += 3;
                        closed = true;
                        break;
                    }
                    let c = chars[i];
                    raw.push(c);
                    if c == '\n' {
                        line += 1;
                        col = 1;
                    } else {
                        col += 1;
                    }
                    i += 1;
                }
                if !closed {
                    return Err(Diagnostic::error_with_details(
                        "E001",
                        ErrorKind::LexError,
                        "Незакрытая многострочная сырая строка r\"\"\"...\"\"\"",
                        "Добавьте закрывающие три кавычки '\"\"\"'.",
                        Span::new(start_line, start_col, 4),
                    ));
                }
                tokens.push(Token {
                    kind: TokenKind::StringLit(raw),
                    span: Span::new(start_line, start_col, 4),
                });
                continue;
            } else {
                i += 2;
                col += 2;
                let mut raw = String::new();
                let mut closed = false;
                while i < len {
                    let c = chars[i];
                    if c == '"' {
                        i += 1;
                        col += 1;
                        closed = true;
                        break;
                    }
                    if c == '\n' {
                        return Err(Diagnostic::error_with_details(
                            "E001",
                            ErrorKind::LexError,
                            "Незакрытая сырая строка перед переносом строки",
                            "Для многострочных сырых строк используйте r\"\"\"...\"\"\".",
                            Span::new(start_line, start_col, 2),
                        ));
                    }
                    raw.push(c);
                    i += 1;
                    col += 1;
                }
                if !closed {
                    return Err(Diagnostic::error_with_details(
                        "E001",
                        ErrorKind::LexError,
                        "Незакрытая сырая строка r\"...\"",
                        "Добавьте закрывающую кавычку '\"'.",
                        Span::new(start_line, start_col, 2),
                    ));
                }
                tokens.push(Token {
                    kind: TokenKind::StringLit(raw),
                    span: Span::new(start_line, start_col, col.saturating_sub(start_col)),
                });
                continue;
            }
        }

        // Многострочный строковый литерал """..."""
        if ch == '"' && i + 2 < len && chars[i + 1] == '"' && chars[i + 2] == '"' {
            i += 3;
            col += 3;
            let (kind, tok_len) = lex_string_body(
                &chars,
                &mut i,
                &mut line,
                &mut col,
                start_line,
                start_col,
                true,
            )?;
            tokens.push(Token {
                kind,
                span: Span::new(start_line, start_col, tok_len),
            });
            continue;
        }

        // Обычный строковый литерал "..." (поддерживает интерполяцию {expr} и {{ / }})
        if ch == '"' {
            i += 1;
            col += 1;
            let (kind, tok_len) = lex_string_body(
                &chars,
                &mut i,
                &mut line,
                &mut col,
                start_line,
                start_col,
                false,
            )?;
            tokens.push(Token {
                kind,
                span: Span::new(start_line, start_col, tok_len),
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
                "trait" => TokenKind::Trait,
                "impl" => TokenKind::Impl,
                "where" => TokenKind::Where,
                "dyn" => TokenKind::Dyn,
                "type" => TokenKind::Type,
                "namespace" => TokenKind::Namespace,
                "use" => TokenKind::Use,
                "pkg" => TokenKind::Pkg,
                "static" => TokenKind::Static,
                "move" => TokenKind::Move,
                "let" => TokenKind::Let,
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

        // Двухсимвольный оператор ->
        if ch == '-' && i + 1 < len && chars[i + 1] == '>' {
            tokens.push(Token {
                kind: TokenKind::Arrow,
                span: Span::new(start_line, start_col, 2),
            });
            i += 2;
            col += 2;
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
            let allow_eq = enum_brace_depth > 0
                || tokens.iter().rev().take_while(|t| !matches!(t.kind, TokenKind::Semicolon | TokenKind::LBrace | TokenKind::RBrace)).any(|t| matches!(t.kind, TokenKind::Let | TokenKind::Type | TokenKind::Const));
            if allow_eq {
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
                "Замените '=' на ':=' для присваивания или на '==' для проверки равенства (знак '=' допустим в enum, type, let и параметрах по умолчанию).",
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

#[allow(clippy::too_many_arguments)]
fn lex_string_body(
    chars: &[char],
    i: &mut usize,
    line: &mut usize,
    col: &mut usize,
    start_line: usize,
    start_col: usize,
    multiline: bool,
) -> MlgResult<(TokenKind, usize)> {
    let len = chars.len();
    let mut segments: Vec<InterpLexSegment> = Vec::new();
    let mut lit_buf = String::new();
    let mut has_interp = false;
    let mut closed = false;

    while *i < len {
        let c = chars[*i];
        if multiline {
            if *i + 2 < len && chars[*i] == '"' && chars[*i + 1] == '"' && chars[*i + 2] == '"' {
                *i += 3;
                *col += 3;
                closed = true;
                break;
            }
        } else if c == '"' {
            *i += 1;
            *col += 1;
            closed = true;
            break;
        } else if c == '\n' {
            return Err(Diagnostic::error_with_details(
                "E001",
                ErrorKind::LexError,
                "Незакрытый строковый литерал перед переносом строки",
                "Закройте строку символом '\"', используйте '\\n' или многострочную строку '\"\"\"...\"\"\"'.",
                Span::new(start_line, start_col, 1),
            ));
        }

        if c == '\\' {
            *i += 1;
            *col += 1;
            if *i >= len {
                break;
            }
            match chars[*i] {
                'n' => lit_buf.push('\n'),
                'r' => lit_buf.push('\r'),
                't' => lit_buf.push('\t'),
                '0' => lit_buf.push('\0'),
                '\\' => lit_buf.push('\\'),
                '"' => lit_buf.push('"'),
                '{' => lit_buf.push('{'),
                '}' => lit_buf.push('}'),
                'x' if *i + 2 < len => {
                    let hex: String = [chars[*i + 1], chars[*i + 2]].iter().collect();
                    if let Ok(byte_val) = u8::from_str_radix(&hex, 16) {
                        lit_buf.push(byte_val as char);
                        *i += 2;
                        *col += 2;
                    } else {
                        lit_buf.push('\\');
                        lit_buf.push('x');
                    }
                }
                other => {
                    lit_buf.push('\\');
                    lit_buf.push(other);
                }
            }
            *i += 1;
            *col += 1;
            continue;
        }

        // Экранирование {{ -> { и }} -> }
        if c == '{' && *i + 1 < len && chars[*i + 1] == '{' {
            lit_buf.push('{');
            *i += 2;
            *col += 2;
            continue;
        }
        if c == '}' && *i + 1 < len && chars[*i + 1] == '}' {
            lit_buf.push('}');
            *i += 2;
            *col += 2;
            continue;
        }

        // Пустой {} сохраняется как литеральный плейсхолдер для обратной совместимости с System.format(...)
        if c == '{' && *i + 1 < len && chars[*i + 1] == '}' {
            lit_buf.push_str("{}");
            *i += 2;
            *col += 2;
            continue;
        }

        // Интерполяция {выражение} или {выражение:спецификатор}
        if c == '{' {
            let expr_line = *line;
            let expr_col = *col + 1;
            *i += 1;
            *col += 1;

            let mut brace_depth = 1usize;
            let mut paren_depth = 0usize;
            let mut bracket_depth = 0usize;
            let mut in_inner_str = false;
            let mut in_inner_char = false;
            let mut raw_expr = String::new();
            let mut format_spec: Option<String> = None;
            let mut reading_spec = false;
            let mut found_close = false;

            while *i < len {
                let ic = chars[*i];
                if !in_inner_str && !in_inner_char && ic == '}' && brace_depth == 1 {
                    *i += 1;
                    *col += 1;
                    found_close = true;
                    break;
                }
                if ic == '\n' && !multiline {
                    return Err(Diagnostic::error_with_details(
                        "E001",
                        ErrorKind::LexError,
                        "Незакрытое выражение интерполяции '{...}' в строке",
                        "Закройте фигурную скобку '}' внутри строки или экранируйте её как '{{'.",
                        Span::new(expr_line, expr_col, 1),
                    ));
                }

                if in_inner_str {
                    if reading_spec {
                        return Err(Diagnostic::error(
                            ErrorKind::FormatError,
                            "Строковый литерал не допускается внутри спецификатора формата",
                            Span::new(*line, *col, 1),
                        ));
                    }
                    raw_expr.push(ic);
                    if ic == '\\' && *i + 1 < len {
                        *i += 1;
                        *col += 1;
                        raw_expr.push(chars[*i]);
                    } else if ic == '"' {
                        in_inner_str = false;
                    }
                } else if in_inner_char {
                    raw_expr.push(ic);
                    if ic == '\\' && *i + 1 < len {
                        *i += 1;
                        *col += 1;
                        raw_expr.push(chars[*i]);
                    } else if ic == '\'' {
                        in_inner_char = false;
                    }
                } else if reading_spec {
                    if let Some(ref mut spec) = format_spec {
                        spec.push(ic);
                    }
                } else {
                    match ic {
                        '"' => {
                            in_inner_str = true;
                            raw_expr.push(ic);
                        }
                        '\'' => {
                            in_inner_char = true;
                            raw_expr.push(ic);
                        }
                        '{' => {
                            brace_depth += 1;
                            raw_expr.push(ic);
                        }
                        '}' => {
                            brace_depth = brace_depth.saturating_sub(1);
                            raw_expr.push(ic);
                        }
                        '(' => {
                            paren_depth += 1;
                            raw_expr.push(ic);
                        }
                        ')' => {
                            paren_depth = paren_depth.saturating_sub(1);
                            raw_expr.push(ic);
                        }
                        '[' => {
                            bracket_depth += 1;
                            raw_expr.push(ic);
                        }
                        ']' => {
                            bracket_depth = bracket_depth.saturating_sub(1);
                            raw_expr.push(ic);
                        }
                        ':' if brace_depth == 1
                            && paren_depth == 0
                            && bracket_depth == 0
                            && *i + 1 < len
                            && chars[*i + 1] != ':'
                            && chars[*i + 1] != '=' =>
                        {
                            reading_spec = true;
                            format_spec = Some(String::new());
                        }
                        ':' if *i + 1 < len && (chars[*i + 1] == ':' || chars[*i + 1] == '=') => {
                            raw_expr.push(ic);
                            *i += 1;
                            *col += 1;
                            raw_expr.push(chars[*i]);
                        }
                        _ => raw_expr.push(ic),
                    }
                }

                if ic == '\n' {
                    *line += 1;
                    *col = 1;
                } else {
                    *col += 1;
                }
                *i += 1;
            }

            if !found_close {
                return Err(Diagnostic::error_with_details(
                    "E001",
                    ErrorKind::LexError,
                    "Незакрытая фигурная скобка '{' в интерполяции строки",
                    "Закройте '{...}' или используйте '{{' для вывода самой скобки.",
                    Span::new(expr_line, expr_col, 1),
                ));
            }

            let trimmed = raw_expr.trim();
            if trimmed.is_empty() {
                if let Some(spec) = format_spec {
                    // Заглушка для "{:02}" в System.format
                    lit_buf.push('{');
                    lit_buf.push(':');
                    lit_buf.push_str(&spec);
                    lit_buf.push('}');
                    continue;
                }
            }

            // Похоже ли содержимое на JSON-объект вида {"key": ...}? Если строка содержит кавычку в самом начале —
            // даём подсказку, что в JSON следует использовать r"..." или {{ }}.
            has_interp = true;
            if !lit_buf.is_empty() {
                segments.push(InterpLexSegment::Literal(std::mem::take(&mut lit_buf)));
            }
            segments.push(InterpLexSegment::Expr {
                raw_expr,
                format_spec,
                line: expr_line,
                col: expr_col,
            });
            continue;
        }

        lit_buf.push(c);
        if c == '\n' {
            *line += 1;
            *col = 1;
        } else {
            *col += 1;
        }
        *i += 1;
    }

    if !closed {
        return Err(Diagnostic::error_with_details(
            "E001",
            ErrorKind::LexError,
            if multiline {
                "Незакрытая многострочная строка \"\"\"...\"\"\""
            } else {
                "Незакрытый строковый литерал"
            },
            "Добавьте закрывающие кавычки в конце строки.",
            Span::new(start_line, start_col, 1),
        ));
    }

    let tok_len = if multiline {
        3
    } else {
        (*col).saturating_sub(start_col)
    };
    if !has_interp {
        Ok((TokenKind::StringLit(lit_buf), tok_len))
    } else {
        if !lit_buf.is_empty() {
            segments.push(InterpLexSegment::Literal(lit_buf));
        }
        Ok((TokenKind::InterpString(segments), tok_len))
    }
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

    #[test]
    fn test_interpolation_raw_and_multiline_strings() {
        let toks = tokenize("r\"a\\b{x}\"; \"\"\"hi {name:.2}\"\"\"; \"{}\";").unwrap();
        assert!(matches!(&toks[0].kind, TokenKind::StringLit(s) if s == "a\\b{x}"));
        assert!(matches!(&toks[2].kind, TokenKind::InterpString(segs) if segs.len() == 2));
        assert!(matches!(&toks[4].kind, TokenKind::StringLit(s) if s == "{}"));
    }
}
