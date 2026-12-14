use crate::ast::*;
use crate::error::{ClearanceLevel, Diagnostic, ErrorKind, MlgResult, Span};
use crate::lexer::{DocCommentLine, Token, TokenKind};
use malgorath_win::validate_vault_architectures;
use malgorath_win32::{HostArchCaps, TargetArch};

#[derive(Default)]
struct AttributeSet {
    clearance: Option<ClearanceLevel>,
    danger: bool,
    budget: Option<u64>,
    lang_ver: Option<String>,
    manual_memory: bool,
    is_test: bool,
    c_layout: bool,
    span: Span,
}

pub struct Parser {
    tokens: Vec<Token>,
    docs: Vec<DocCommentLine>,
    pos: usize,
    eof_fallback: Token,
    pub recovered_diagnostics: Vec<Diagnostic>,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self::new_with_docs(tokens, Vec::new())
    }

    pub fn new_with_docs(tokens: Vec<Token>, docs: Vec<DocCommentLine>) -> Self {
        let fallback_span = tokens.last().map(|t| t.span).unwrap_or_else(Span::unknown);
        Self {
            tokens,
            docs,
            pos: 0,
            eof_fallback: Token {
                kind: TokenKind::Eof,
                span: fallback_span,
            },
            recovered_diagnostics: Vec::new(),
        }
    }

    fn doc_for_line(&self, decl_line: usize) -> Option<String> {
        if self.docs.is_empty() || decl_line <= 1 {
            return None;
        }
        let mut lines = Vec::new();
        let mut expected_line = decl_line - 1;
        // Допускаем 1-2 строки атрибутов (#[...]) между /// и объявлением
        let mut skipped_attrs = 0usize;
        for d in self.docs.iter().rev() {
            if d.line == expected_line {
                lines.push(d.text.clone());
                if expected_line > 1 {
                    expected_line -= 1;
                } else {
                    break;
                }
            } else if lines.is_empty() && d.line < decl_line && decl_line - d.line <= 3 && skipped_attrs == 0 {
                skipped_attrs = 1;
                expected_line = d.line.saturating_sub(1);
                lines.push(d.text.clone());
            } else if d.line < expected_line {
                break;
            }
        }
        if lines.is_empty() {
            None
        } else {
            lines.reverse();
            Some(lines.join("\n"))
        }
    }

    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .or_else(|| self.tokens.last())
            .unwrap_or(&self.eof_fallback)
    }

    fn peek_at(&self, offset: usize) -> &Token {
        let idx = self.pos.saturating_add(offset);
        self.tokens
            .get(idx)
            .or_else(|| self.tokens.last())
            .unwrap_or(&self.eof_fallback)
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn check(&self, kind: &TokenKind) -> bool {
        std::mem::discriminant(&self.peek().kind) == std::mem::discriminant(kind)
    }

    fn is_eof(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Eof)
    }

    fn expect(&mut self, expected: TokenKind, msg: &str) -> MlgResult<Token> {
        if self.check(&expected) {
            Ok(self.advance())
        } else {
            let tok = self.peek();
            let hint = match expected {
                TokenKind::Semicolon => "Добавьте ';' в конце инструкции.",
                TokenKind::SealClose => "Закройте блок маркером '}>'.",
                TokenKind::RParen => "Проверьте парность круглых скобок '(...)'.",
                TokenKind::RBrace => "Закройте блок фигурной скобкой '}'.",
                TokenKind::RBracket => "Закройте квадратную скобку ']'.",
                _ => "Проверьте синтаксис, парность скобок и наличие ';' в конце инструкции.",
            };
            Err(Diagnostic::error_with_details(
                "E002",
                ErrorKind::ParseError,
                format!("{} (встречено {:?})", msg, tok.kind),
                hint,
                tok.span,
            ))
        }
    }

    /// Разбирает закрывающую '>' в обобщённых типах, включая вложенные '>>' (Shr).
    fn expect_type_gt(&mut self, msg: &str) -> MlgResult<Token> {
        if self.check(&TokenKind::Shr) {
            let sp = self.peek().span;
            if let Some(tok) = self.tokens.get_mut(self.pos) {
                tok.kind = TokenKind::Gt;
                tok.span = Span::new(sp.line, sp.column + 1, 1);
            }
            return Ok(Token {
                kind: TokenKind::Gt,
                span: Span::new(sp.line, sp.column, 1),
            });
        }
        self.expect(TokenKind::Gt, msg)
    }

    fn expect_ident(&mut self, msg: &str) -> MlgResult<(String, Span)> {
        let tok = self.peek().clone();
        match &tok.kind {
            TokenKind::Ident(s) => {
                let name = s.clone();
                self.advance();
                Ok((name, tok.span))
            }
            _ => Err(Diagnostic::error_with_details(
                "E002",
                ErrorKind::ParseError,
                format!("{} (встречено {:?})", msg, tok.kind),
                "Укажите корректное имя идентификатора (буквы, цифры и '_').",
                tok.span,
            )),
        }
    }

    fn expect_member_ident(&mut self, msg: &str) -> MlgResult<(String, Span)> {
        let tok = self.peek().clone();
        let name = match &tok.kind {
            TokenKind::Ident(s) => Some(s.clone()),
            TokenKind::Open => Some("open".to_string()),
            TokenKind::Locked => Some("locked".to_string()),
            TokenKind::Guarded => Some("guarded".to_string()),
            TokenKind::InMode => Some("in".to_string()),
            TokenKind::RefMode => Some("ref".to_string()),
            TokenKind::OwnMode => Some("own".to_string()),
            TokenKind::Imm => Some("imm".to_string()),
            TokenKind::Mut => Some("mut".to_string()),
            TokenKind::Match => Some("match".to_string()),
            TokenKind::Case => Some("case".to_string()),
            TokenKind::For => Some("for".to_string()),
            TokenKind::While => Some("while".to_string()),
            TokenKind::Loop => Some("loop".to_string()),
            TokenKind::If => Some("if".to_string()),
            TokenKind::Else => Some("else".to_string()),
            TokenKind::Break => Some("break".to_string()),
            TokenKind::Continue => Some("continue".to_string()),
            TokenKind::Return => Some("return".to_string()),
            TokenKind::Cast => Some("cast".to_string()),
            TokenKind::As => Some("as".to_string()),
            TokenKind::Label => Some("label".to_string()),
            _ => None,
        };
        if let Some(n) = name {
            self.advance();
            Ok((n, tok.span))
        } else {
            Err(Diagnostic::error_with_details(
                "E002",
                ErrorKind::ParseError,
                format!("{} (встречено {:?})", msg, tok.kind),
                "Укажите корректное имя метода или поля после '.' или '->>'.",
                tok.span,
            ))
        }
    }

    fn expect_end_marker_name(&mut self) -> MlgResult<(String, Span)> {
        let tok = self.peek().clone();
        match &tok.kind {
            TokenKind::Ident(s) => {
                let name = s.clone();
                self.advance();
                Ok((name, tok.span))
            }
            TokenKind::Branch => {
                self.advance();
                Ok(("branch".to_string(), tok.span))
            }
            TokenKind::Loopforge => {
                self.advance();
                Ok(("loopforge".to_string(), tok.span))
            }
            TokenKind::If => {
                self.advance();
                Ok(("if".to_string(), tok.span))
            }
            TokenKind::While => {
                self.advance();
                Ok(("while".to_string(), tok.span))
            }
            TokenKind::For => {
                self.advance();
                Ok(("for".to_string(), tok.span))
            }
            TokenKind::Match => {
                self.advance();
                Ok(("match".to_string(), tok.span))
            }
            _ => Err(Diagnostic::error_with_details(
                "E004",
                ErrorKind::TerminatorMismatch,
                format!(
                    "Ожидалось имя блока внутри терминатора (встречено {:?})",
                    tok.kind
                ),
                "Имя внутри ::end[Имя]; должно совпадать с именем закрываемого блока.",
                tok.span,
            )),
        }
    }

    fn parse_named_terminator(&mut self, marker: &str, expected_name: &str) -> MlgResult<()> {
        let dc = self.peek().clone();
        if !matches!(dc.kind, TokenKind::DoubleColon) {
            return Err(Diagnostic::error_with_details(
                "E004",
                ErrorKind::TerminatorMismatch,
                format!("Ожидался терминатор '::{}[{}];'", marker, expected_name),
                format!(
                    "Добавьте '::{}[{}];' сразу после закрытия блока.",
                    marker, expected_name
                ),
                dc.span,
            ));
        }
        self.advance();
        let (kw, kw_span) = self.expect_ident(&format!("Ожидалось '{}' после '::'", marker))?;
        if kw != marker {
            return Err(Diagnostic::error_with_details(
                "E004",
                ErrorKind::TerminatorMismatch,
                format!(
                    "Ожидался терминатор '::{}[{}];', встречено '::{}'",
                    marker, expected_name, kw
                ),
                format!("Замените '::{}' на '::{}[{}];'.", kw, marker, expected_name),
                kw_span,
            ));
        }
        self.expect(
            TokenKind::LBracket,
            &format!("Ожидалась '[' после '::{}'", marker),
        )?;
        let (actual_name, name_span) = self.expect_end_marker_name()?;
        if actual_name != expected_name {
            return Err(Diagnostic::error_with_details(
                "E004",
                ErrorKind::TerminatorMismatch,
                format!(
                    "Несовпадение терминатора блока: ожидалось '::{}[{}];', но найдено '::{}[{}];'",
                    marker, expected_name, marker, actual_name
                ),
                format!("Исправьте имя блока в терминаторе на '{}'.", expected_name),
                name_span,
            ));
        }
        self.expect(TokenKind::RBracket, "Ожидалась ']' после имени блока")?;
        self.expect(
            TokenKind::Semicolon,
            "Ожидалась ';' после терминатора блока",
        )?;
        Ok(())
    }

    fn parse_end_terminator(&mut self, expected_name: &str) -> MlgResult<()> {
        self.parse_named_terminator("end", expected_name)
    }

    /// Точка восстановления при синтаксических ошибках для LSP.
    fn synchronize_to_boundary(&mut self) {
        while !self.is_eof() {
            match self.peek().kind {
                TokenKind::Semicolon => {
                    self.advance();
                    return;
                }
                TokenKind::SealClose | TokenKind::RBrace => {
                    return;
                }
                TokenKind::Seal
                | TokenKind::Rune
                | TokenKind::Struct
                | TokenKind::Enum
                | TokenKind::Const
                | TokenKind::Include
                | TokenKind::Defer
                | TokenKind::Unsafe
                | TokenKind::Branch
                | TokenKind::Loopforge
                | TokenKind::If
                | TokenKind::While
                | TokenKind::For
                | TokenKind::Match
                | TokenKind::ForgeTry
                | TokenKind::ArenaForge
                | TokenKind::Open
                | TokenKind::Locked
                | TokenKind::Guarded => return,
                _ => {
                    self.advance();
                }
            }
        }
    }

    /// Разбор с восстановлением после ошибок (используется LSP для показа нескольких ошибок сразу).
    pub fn parse_program_recovering(&mut self) -> (Option<Program>, Vec<Diagnostic>) {
        self.recovered_diagnostics.clear();
        let res = self.parse_program_inner(true);
        let mut diags = std::mem::take(&mut self.recovered_diagnostics);
        match res {
            Ok(prog) => (Some(prog), diags),
            Err(d) => {
                diags.insert(0, d);
                (None, diags)
            }
        }
    }

    /// Строгий разбор программы (останавливается на первой ошибке).
    pub fn parse_program(&mut self) -> MlgResult<Program> {
        self.parse_program_inner(false)
    }

    fn parse_program_inner(&mut self, recover: bool) -> MlgResult<Program> {
        let mut pre_clearance: Option<(ClearanceLevel, Span)> = None;
        let mut pre_budget: Option<(u64, Span)> = None;
        let mut pre_lang: Option<(String, Span)> = None;
        let mut manual_memory = false;

        while self.check(&TokenKind::AttrOpen) {
            let attrs = self.parse_attribute_block()?;
            if let Some(c) = attrs.clearance {
                pre_clearance = Some((c, attrs.span));
            }
            if let Some(b) = attrs.budget {
                pre_budget = Some((b, attrs.span));
            }
            if let Some(l) = attrs.lang_ver {
                pre_lang = Some((l, attrs.span));
            }
            if attrs.manual_memory {
                manual_memory = true;
            }
        }

        // 1. Обязательная директива forge::entry["имя_программы"];
        let entry_span = self.peek().span;
        if !self.check(&TokenKind::Forge) {
            return Err(Diagnostic::error_with_details(
                "E003",
                ErrorKind::PrologueError,
                "Отсутствует обязательный пролог: файл должен начинаться с 'forge::entry[\"имя_программы\"];'",
                "Добавьте в начало файла строки: forge::entry[\"app\"]; #[lang(3.3)] vault<Program@1.0, System@1.0>::bind; #[clearance(user)] #[budget(100)]",
                entry_span,
            ));
        }
        self.advance();
        self.expect(
            TokenKind::DoubleColon,
            "Ожидалось '::' после 'forge' в прологе",
        )?;
        let (entry_kw, entry_kw_span) = self.expect_ident("Ожидалось 'entry' после 'forge::'")?;
        if entry_kw != "entry" {
            return Err(Diagnostic::error_with_details(
                "E003",
                ErrorKind::PrologueError,
                format!(
                    "Ожидалось 'forge::entry[...]', встречено 'forge::{}'",
                    entry_kw
                ),
                "Используйте директиву forge::entry[\"имя\"];.",
                entry_kw_span,
            ));
        }
        self.expect(TokenKind::LBracket, "Ожидалась '[' после 'forge::entry'")?;
        let entry_name = match self.peek().kind.clone() {
            TokenKind::StringLit(s) => {
                self.advance();
                if s.trim().is_empty() {
                    return Err(Diagnostic::error(
                        ErrorKind::PrologueError,
                        "Имя программы внутри 'forge::entry[\"\"]' не может быть пустым",
                        entry_span,
                    ));
                }
                s
            }
            _ => {
                return Err(Diagnostic::error(
                    ErrorKind::PrologueError,
                    "Ожидался строковый литерал с именем программы внутри 'forge::entry[\"...\"]'",
                    self.peek().span,
                ));
            }
        };
        self.expect(TokenKind::RBracket, "Ожидалась ']' после имени программы")?;
        self.expect(
            TokenKind::Semicolon,
            "Ожидалась ';' после 'forge::entry[...]'",
        )?;

        while self.check(&TokenKind::AttrOpen) {
            let attrs = self.parse_attribute_block()?;
            if let Some(c) = attrs.clearance {
                pre_clearance = Some((c, attrs.span));
            }
            if let Some(b) = attrs.budget {
                pre_budget = Some((b, attrs.span));
            }
            if let Some(l) = attrs.lang_ver {
                pre_lang = Some((l, attrs.span));
            }
            if attrs.manual_memory {
                manual_memory = true;
            }
        }

        // 2. Обязательная директива vault<Program@1.0, System@1.0>::bind;
        let vault_span = self.peek().span;
        if !self.check(&TokenKind::Vault) {
            return Err(Diagnostic::error_with_details(
                "E003",
                ErrorKind::PrologueError,
                "Отсутствует обязательная директива 'vault<Program@1.0, System@1.0>::bind;' после 'forge::entry'",
                "Укажите подключаемые модули: vault<Program@1.0, System@1.0>::bind;.",
                vault_span,
            ));
        }
        self.advance();
        self.expect(TokenKind::Lt, "Ожидалось '<' после 'vault'")?;
        let mut bindings = Vec::new();
        loop {
            let (mod_name, mod_span) =
                self.expect_ident("Ожидалось имя модуля внутри 'vault<...>'")?;
            if !self.check(&TokenKind::At) {
                return Err(Diagnostic::error(
                    ErrorKind::PrologueError,
                    format!(
                        "Модуль '{}' в vault обязан указывать '@версия' (например, {}@1.0)",
                        mod_name, mod_name
                    ),
                    self.peek().span,
                ));
            }
            self.advance();
            let ver_tok = self.peek().clone();
            let version = match &ver_tok.kind {
                TokenKind::FloatLit { raw, .. } => {
                    let v = raw.clone();
                    self.advance();
                    v
                }
                TokenKind::IntLit(n) => {
                    let v = n.to_string();
                    self.advance();
                    v
                }
                _ => {
                    return Err(Diagnostic::error(
                        ErrorKind::PrologueError,
                        format!(
                            "Ожидался номер версии модуля после '{}@' (например, 1.0)",
                            mod_name
                        ),
                        ver_tok.span,
                    ));
                }
            };
            bindings.push(VaultBinding {
                module: mod_name,
                version,
                span: mod_span,
            });
            if self.check(&TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(TokenKind::Gt, "Ожидалось '>' для закрытия 'vault<...>'")?;
        self.expect(
            TokenKind::DoubleColon,
            "Ожидалось '::bind;' после 'vault<...>'",
        )?;
        let (bind_kw, bind_span) = self.expect_ident("Ожидалось 'bind' после '::'")?;
        if bind_kw != "bind" {
            return Err(Diagnostic::error(
                ErrorKind::PrologueError,
                format!("Ожидалось '::bind;', встречено '::{}'", bind_kw),
                bind_span,
            ));
        }
        self.expect(TokenKind::Semicolon, "Ожидалась ';' после '::bind'")?;
        Self::validate_bindings(&bindings, vault_span)?;

        // 3. Обязательные атрибуты файла #[clearance(...)], #[budget(N)] и #[lang(3.3)] / #[memory(manual)]
        while self.check(&TokenKind::AttrOpen)
            && (pre_clearance.is_none() || pre_budget.is_none() || pre_lang.is_none() || !manual_memory)
        {
            if pre_clearance.is_some()
                && pre_budget.is_some()
                && matches!(
                    self.peek_at(1).kind,
                    TokenKind::Ident(ref s) if s != "lang" && s != "memory" && s != "clearance" && s != "budget"
                )
            {
                break;
            }
            if pre_clearance.is_some()
                && pre_budget.is_some()
                && matches!(self.peek_at(1).kind, TokenKind::Ident(ref s) if s == "test" || s == "danger" || s == "repr")
            {
                break;
            }
            let attrs = self.parse_attribute_block()?;
            if let Some(c) = attrs.clearance {
                pre_clearance = Some((c, attrs.span));
            }
            if let Some(b) = attrs.budget {
                pre_budget = Some((b, attrs.span));
            }
            if let Some(l) = attrs.lang_ver {
                pre_lang = Some((l, attrs.span));
            }
            if attrs.manual_memory {
                manual_memory = true;
            }
        }

        let lang_version = if let Some((ver, ver_span)) = pre_lang {
            if !matches!(ver.as_str(), "2.0" | "3.0" | "3.1" | "3.2" | "3.3") {
                return Err(Diagnostic::error_with_details(
                    "E027",
                    ErrorKind::VersionError,
                    format!(
                        "Неподдерживаемая версия языка #[lang({})] (поддерживаются 2.0..3.3)",
                        ver
                    ),
                    "Укажите #[lang(3.3)] или запустите 'malgo-raf --migrate <файл.mlg>'.",
                    ver_span,
                ));
            }
            ver
        } else {
            "2.0".to_string()
        };

        let (file_clearance, file_clearance_span) = pre_clearance.ok_or_else(|| {
            Diagnostic::error_with_details(
                "E003",
                ErrorKind::PrologueError,
                "Отсутствует обязательный атрибут уровня доступа '#[clearance(user|kernel|root)]' в прологе файла",
                "Добавьте строку '#[clearance(user)]' перед кодом программы.",
                self.peek().span,
            )
        })?;

        let (budget, budget_span) = pre_budget.ok_or_else(|| {
            Diagnostic::error_with_details(
                "E003",
                ErrorKind::PrologueError,
                "Отсутствует обязательный лимит вычислительной стоимости '#[budget(N)]' в прологе файла",
                "Добавьте строку '#[budget(100)]' перед кодом программы.",
                self.peek().span,
            )
        })?;

        // 4. Разбор элементов верхнего уровня
        let mut items = Vec::new();
        let mut includes = Vec::new();
        while !self.is_eof() {
            let item_res = self.parse_top_level_item();
            match item_res {
                Ok(it) => {
                    if let TopLevelItem::Include(ref inc) = it {
                        includes.push(inc.clone());
                    }
                    items.push(it);
                }
                Err(d) => {
                    if recover {
                        self.recovered_diagnostics.push(d);
                        let before = self.pos;
                        self.synchronize_to_boundary();
                        if self.pos == before && !self.is_eof() {
                            self.advance();
                        }
                    } else {
                        return Err(d);
                    }
                }
            }
        }

        Ok(Program {
            lang_version,
            entry_name,
            entry_span,
            bindings,
            file_clearance,
            file_clearance_span,
            budget,
            budget_span,
            manual_memory,
            includes,
            items,
        })
    }

    fn parse_top_level_item(&mut self) -> MlgResult<TopLevelItem> {
        let mut combined_clr = None;
        let mut combined_danger = false;
        let mut is_test = false;
        let mut c_layout = false;

        while self.check(&TokenKind::AttrOpen) {
            let attrs = self.parse_attribute_block()?;
            if attrs.clearance.is_some() {
                combined_clr = attrs.clearance;
            }
            if attrs.danger {
                combined_danger = true;
            }
            if attrs.is_test {
                is_test = true;
            }
            if attrs.c_layout {
                c_layout = true;
            }
        }

        if self.check(&TokenKind::Include) {
            return Ok(TopLevelItem::Include(self.parse_include(Visibility::Open)?));
        }

        if matches!(
            self.peek().kind,
            TokenKind::Open | TokenKind::Locked | TokenKind::Guarded
        ) {
            let next_kind = &self.peek_at(1).kind;
            match next_kind {
                TokenKind::Include => {
                    let vis = self.parse_visibility_kw();
                    return Ok(TopLevelItem::Include(self.parse_include(vis)?));
                }
                TokenKind::Enum => {
                    let vis = self.parse_visibility_kw();
                    return Ok(TopLevelItem::Enum(self.parse_enum(vis)?));
                }
                TokenKind::Struct => {
                    let vis = self.parse_visibility_kw();
                    return Ok(TopLevelItem::Struct(self.parse_struct(vis, c_layout)?));
                }
                TokenKind::Const => {
                    let vis = self.parse_visibility_kw();
                    return Ok(TopLevelItem::Const(self.parse_const(vis)?));
                }
                TokenKind::Seal => {
                    let vis = self.parse_visibility_kw();
                    let s = self.parse_seal(vis, combined_clr, combined_danger, is_test)?;
                    return Ok(TopLevelItem::Seal(s));
                }
                _ => {}
            }
        }

        if self.check(&TokenKind::Rune) {
            Ok(TopLevelItem::Rune(self.parse_rune()?))
        } else if self.check(&TokenKind::Enum) {
            Ok(TopLevelItem::Enum(self.parse_enum(Visibility::Open)?))
        } else if self.check(&TokenKind::Struct) {
            Ok(TopLevelItem::Struct(self.parse_struct(Visibility::Open, c_layout)?))
        } else if self.check(&TokenKind::Const) {
            Ok(TopLevelItem::Const(self.parse_const(Visibility::Open)?))
        } else if self.check(&TokenKind::Seal) {
            Ok(TopLevelItem::Seal(self.parse_seal(
                Visibility::Open,
                combined_clr,
                combined_danger,
                is_test,
            )?))
        } else {
            if combined_clr.is_some() || combined_danger || is_test || c_layout {
                return Err(Diagnostic::error(
                    ErrorKind::ParseError,
                    "После атрибута на верхнем уровне ожидалось объявление 'seal' или 'struct'",
                    self.peek().span,
                ));
            }
            Ok(TopLevelItem::Stmt(self.parse_stmt()?))
        }
    }

    fn parse_visibility_kw(&mut self) -> Visibility {
        let tok = self.advance();
        match tok.kind {
            TokenKind::Locked => Visibility::Locked,
            TokenKind::Guarded => Visibility::Guarded,
            _ => Visibility::Open,
        }
    }

    fn parse_include(&mut self, visibility: Visibility) -> MlgResult<IncludeDirective> {
        let tok = self.expect(TokenKind::Include, "Ожидалось 'include'")?;
        let path = match self.peek().kind.clone() {
            TokenKind::StringLit(s) => {
                self.advance();
                s
            }
            _ => {
                return Err(Diagnostic::error(
                    ErrorKind::ParseError,
                    "После 'include' ожидался путь к файлу в кавычках, например include \"math.mlg\";",
                    self.peek().span,
                ));
            }
        };
        let alias = if self.check(&TokenKind::As) {
            self.advance();
            let (a, _) = self.expect_ident("Ожидался псевдоним модуля после 'as'")?;
            Some(a)
        } else {
            None
        };
        self.expect(TokenKind::Semicolon, "Ожидалась ';' после 'include'")?;
        Ok(IncludeDirective {
            visibility,
            path,
            alias,
            span: tok.span,
        })
    }

    fn parse_enum(&mut self, visibility: Visibility) -> MlgResult<EnumDef> {
        let tok = self.expect(TokenKind::Enum, "Ожидалось 'enum'")?;
        let (name, _) = self.expect_ident("Ожидалось имя перечисления после 'enum'")?;
        let doc = self.doc_for_line(tok.span.line);

        let is_seal = if self.check(&TokenKind::SealOpen) {
            self.advance();
            true
        } else {
            self.expect(TokenKind::LBrace, "Ожидалось '<{' или '{' для тела 'enum'")?;
            false
        };

        let mut variants = Vec::new();
        while !self.check(&TokenKind::SealClose) && !self.check(&TokenKind::RBrace) && !self.is_eof() {
            let (vname, vspan) = self.expect_ident("Ожидалось имя варианта перечисления")?;
            let mut fields = Vec::new();
            let mut discriminant = None;

            if self.check(&TokenKind::LParen) {
                self.advance();
                let mut idx = 0usize;
                while !self.check(&TokenKind::RParen) && !self.is_eof() {
                    if matches!(self.peek_at(1).kind, TokenKind::Colon) {
                        let (fname, _) = self.expect_ident("Ожидалось имя поля варианта")?;
                        self.expect(TokenKind::Colon, "Ожидалось ':'")?;
                        let fty = self.parse_type()?;
                        fields.push((fname, fty));
                    } else {
                        let fty = self.parse_type()?;
                        fields.push((format!("_{}", idx), fty));
                    }
                    idx += 1;
                    if self.check(&TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(TokenKind::RParen, "Ожидалась ')' после полей варианта enum")?;
            }

            if self.check(&TokenKind::Eq) || self.check(&TokenKind::Assign) {
                self.advance();
                let neg = if self.check(&TokenKind::Minus) {
                    self.advance();
                    true
                } else {
                    false
                };
                match self.peek().kind.clone() {
                    TokenKind::IntLit(n) => {
                        self.advance();
                        discriminant = Some(if neg { -n } else { n });
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            ErrorKind::ParseError,
                            "Дискриминант варианта enum должен быть целым числом",
                            self.peek().span,
                        ));
                    }
                }
            }

            variants.push(EnumVariantDef {
                name: vname,
                fields,
                discriminant,
                span: vspan,
            });

            if self.check(&TokenKind::Comma) || self.check(&TokenKind::Semicolon) {
                self.advance();
            } else {
                break;
            }
        }

        if is_seal {
            self.expect(TokenKind::SealClose, "Ожидалось '}>' в конце 'enum'")?;
        } else {
            self.expect(TokenKind::RBrace, "Ожидалась '}' в конце 'enum'")?;
        }
        if self.check(&TokenKind::DoubleColon) {
            self.parse_end_terminator(&name)?;
        }

        Ok(EnumDef {
            name,
            visibility,
            doc,
            variants,
            span: tok.span,
        })
    }

    fn parse_struct(&mut self, visibility: Visibility, mut c_layout: bool) -> MlgResult<StructDef> {
        let tok = self.expect(TokenKind::Struct, "Ожидалось 'struct'")?;
        let (name, _) = self.expect_ident("Ожидалось имя структуры после 'struct'")?;
        let doc = self.doc_for_line(tok.span.line);

        if self.check(&TokenKind::LBracket) {
            self.advance();
            let (tag, _) = self.expect_ident("Ожидалось 'c' или 'repr_c'")?;
            if tag == "c" || tag == "C" || tag == "repr_c" {
                c_layout = true;
            }
            self.expect(TokenKind::RBracket, "Ожидалась ']' после флага struct")?;
        }

        let is_seal = if self.check(&TokenKind::SealOpen) {
            self.advance();
            true
        } else {
            self.expect(TokenKind::LBrace, "Ожидалось '<{' или '{' для тела 'struct'")?;
            false
        };

        let mut fields = Vec::new();
        while !self.check(&TokenKind::SealClose) && !self.check(&TokenKind::RBrace) && !self.is_eof() {
            let fvis = if matches!(
                self.peek().kind,
                TokenKind::Open | TokenKind::Locked | TokenKind::Guarded
            ) {
                self.parse_visibility_kw()
            } else {
                Visibility::Open
            };
            let fmut = if self.check(&TokenKind::Lt) {
                self.parse_mutability()?
            } else {
                Mutability::Mut
            };
            let (fname, fspan) = self.expect_ident("Ожидалось имя поля struct")?;
            self.expect(TokenKind::Colon, "Ожидалось ':' после имени поля struct")?;
            let fty = self.parse_type()?;
            let default_expr = if self.check(&TokenKind::Assign) {
                self.advance();
                Some(self.parse_expr()?)
            } else {
                None
            };
            if self.check(&TokenKind::Semicolon) || self.check(&TokenKind::Comma) {
                self.advance();
            }
            fields.push(StructFieldDef {
                visibility: fvis,
                mutability: fmut,
                name: fname,
                ty: fty,
                default_expr,
                span: fspan,
            });
        }

        if is_seal {
            self.expect(TokenKind::SealClose, "Ожидалось '}>' в конце 'struct'")?;
        } else {
            self.expect(TokenKind::RBrace, "Ожидалась '}' в конце 'struct'")?;
        }
        if self.check(&TokenKind::DoubleColon) {
            self.parse_end_terminator(&name)?;
        }

        Ok(StructDef {
            name,
            visibility,
            doc,
            c_layout,
            fields,
            span: tok.span,
        })
    }

    fn parse_const(&mut self, visibility: Visibility) -> MlgResult<ConstDef> {
        let tok = self.expect(TokenKind::Const, "Ожидалось 'const'")?;
        let doc = self.doc_for_line(tok.span.line);
        let (name, span) = self.expect_ident("Ожидалось имя константы после 'const'")?;
        self.expect(TokenKind::Colon, "Ожидалось ':' после имени константы")?;
        let ty = self.parse_type()?;
        self.expect(
            TokenKind::Assign,
            "Ожидалось ':=' при инициализации константы 'const'",
        )?;
        let expr = self.parse_expr()?;
        // Допускаем опциональные аннотации для совместимости
        let _ = self.parse_annotations()?;
        self.expect(TokenKind::Semicolon, "Ожидалась ';' после 'const'")?;
        Ok(ConstDef {
            name,
            visibility,
            doc,
            ty,
            expr,
            span,
        })
    }

    pub fn validate_bindings_with_arch(
        bindings: &[VaultBinding],
        target_arch: TargetArch,
        caps: HostArchCaps,
        vault_span: Span,
    ) -> MlgResult<()> {
        Self::validate_bindings(bindings, vault_span)?;
        let names: Vec<String> = bindings.iter().map(|b| b.module.clone()).collect();
        validate_vault_architectures(&names, target_arch, caps, vault_span)
    }

    fn validate_bindings(bindings: &[VaultBinding], vault_span: Span) -> MlgResult<()> {
        const STDLIB_VERSION: &str = "1.0";
        let supported = [
            "Program",
            "System",
            "Algebra",
            "Geometry",
            "Calculus",
            "Complex",
            "SystemCore",
            "Files",
            "Win",
            "Win32",
            "Win64",
            "Time",
            "OS",
            "Hash",
            "Compress",
            "Data",
            "Random",
            "Net",
            "Thread",
            "Mem",
            "Collections",
            "Ffi",
            "Format",
            "Disasm",
            "Diff",
            "Text",
            "Regex",
            "Console",
            "Process",
            "Crypto",
            "Db",
            "BigNum",
            "Log",
            "Image",
            "Gui",
        ];
        let mut has_program = false;
        let mut has_system = false;

        for b in bindings {
            if !supported.contains(&b.module.as_str()) {
                return Err(Diagnostic::error_with_details(
                    "E003",
                    ErrorKind::PrologueError,
                    format!(
                        "Неизвестная библиотека '{}' в директиве vault<...>::bind",
                        b.module
                    ),
                    "Проверьте имя модуля (Program, System, Algebra, Files, Hash, Data, Net, Thread, Mem, Format, Disasm, Diff, Text, Regex, Crypto, Db, BigNum и др.).",
                    b.span,
                ));
            }
            if b.version != STDLIB_VERSION {
                return Err(Diagnostic::error(
                    ErrorKind::PrologueError,
                    format!(
                        "Несовпадение версии библиотеки '{}': установлена {}, запрошена {}",
                        b.module, STDLIB_VERSION, b.version
                    ),
                    b.span,
                ));
            }
            if b.module == "Program" {
                has_program = true;
            }
            if b.module == "System" {
                has_system = true;
            }
        }

        if !has_program || !has_system {
            return Err(Diagnostic::error(
                ErrorKind::PrologueError,
                "Директива vault<...>::bind обязана включать минимум 'Program@1.0' и 'System@1.0'",
                vault_span,
            ));
        }

        let names: Vec<String> = bindings.iter().map(|b| b.module.clone()).collect();
        validate_vault_architectures(&names, TargetArch::Auto, HostArchCaps::detect(), vault_span)?;
        Ok(())
    }

    fn parse_attribute_block(&mut self) -> MlgResult<AttributeSet> {
        let open_tok = self.expect(TokenKind::AttrOpen, "Ожидалось '#['")?;
        let (attr_name, attr_span) = self.expect_ident("Ожидалось имя атрибута внутри '#[...]'")?;
        let mut out = AttributeSet {
            span: open_tok.span,
            ..AttributeSet::default()
        };

        match attr_name.as_str() {
            "clearance" => {
                self.expect(TokenKind::LParen, "Ожидалась '(' после 'clearance'")?;
                let (lvl_name, lvl_span) =
                    self.expect_ident("Ожидался уровень допуска ('user', 'kernel' или 'root')")?;
                out.clearance = Some(ClearanceLevel::parse(&lvl_name).ok_or_else(|| {
                    Diagnostic::error(
                        ErrorKind::ClearanceError,
                        format!(
                            "Неверный уровень допуска '{}': ожидалось 'user', 'kernel' или 'root'",
                            lvl_name
                        ),
                        lvl_span,
                    )
                })?);
                self.expect(TokenKind::RParen, "Ожидалась ')' после уровня допуска")?;
            }
            "budget" => {
                self.expect(TokenKind::LParen, "Ожидалась '(' после 'budget'")?;
                let tok = self.peek().clone();
                match tok.kind {
                    TokenKind::IntLit(n) if n > 0 => {
                        self.advance();
                        out.budget = Some(n as u64);
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            ErrorKind::PrologueError,
                            "Внутри '#[budget(N)]' ожидалось положительное целое число > 0",
                            tok.span,
                        ));
                    }
                }
                self.expect(TokenKind::RParen, "Ожидалась ')' после значения бюджета")?;
            }
            "lang" => {
                self.expect(TokenKind::LParen, "Ожидалась '(' после 'lang'")?;
                let tok = self.peek().clone();
                match tok.kind {
                    TokenKind::FloatLit { raw, .. } => {
                        self.advance();
                        out.lang_ver = Some(raw);
                    }
                    TokenKind::StringLit(s) => {
                        self.advance();
                        out.lang_ver = Some(s);
                    }
                    TokenKind::IntLit(n) => {
                        self.advance();
                        out.lang_ver = Some(format!("{}.0", n));
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            ErrorKind::VersionError,
                            "Внутри '#[lang(...)]' ожидалась версия языка, например 3.3",
                            tok.span,
                        ));
                    }
                }
                self.expect(TokenKind::RParen, "Ожидалась ')' после версии языка")?;
            }
            "memory" => {
                self.expect(TokenKind::LParen, "Ожидалась '(' после 'memory'")?;
                let (m, _) = self.expect_ident("Ожидался режим памяти 'manual'")?;
                if m == "manual" {
                    out.manual_memory = true;
                }
                self.expect(TokenKind::RParen, "Ожидалась ')' после режима памяти")?;
            }
            "repr" => {
                self.expect(TokenKind::LParen, "Ожидалась '(' после 'repr'")?;
                let (r, _) = self.expect_ident("Ожидалось 'C' внутри '#[repr(C)]'")?;
                if r == "C" || r == "c" {
                    out.c_layout = true;
                }
                self.expect(TokenKind::RParen, "Ожидалась ')' после repr")?;
            }
            "test" => {
                out.is_test = true;
            }
            "danger" => {
                out.danger = true;
            }
            other => {
                return Err(Diagnostic::error(
                    ErrorKind::ParseError,
                    format!("Неизвестный атрибут '#[{}]'", other),
                    attr_span,
                ));
            }
        }

        self.expect(TokenKind::RBracket, "Ожидалась ']' для закрытия атрибута")?;
        Ok(out)
    }

    fn parse_mutability(&mut self) -> MlgResult<Mutability> {
        self.expect(
            TokenKind::Lt,
            "После модификатора видимости ожидался признак изменяемости '<imm>' или '<mut>'",
        )?;
        let tok = self.peek().clone();
        let m = match tok.kind {
            TokenKind::Imm => {
                self.advance();
                Mutability::Imm
            }
            TokenKind::Mut => {
                self.advance();
                Mutability::Mut
            }
            _ => {
                return Err(Diagnostic::error(
                    ErrorKind::ParseError,
                    "Внутри '<...>' ожидалось ключевое слово 'imm' или 'mut'",
                    tok.span,
                ));
            }
        };
        self.expect(
            TokenKind::Gt,
            "Ожидалось '>' для закрытия спецификатора изменяемости",
        )?;
        Ok(m)
    }

    fn parse_type_params(&mut self) -> MlgResult<Vec<GenericParam>> {
        let mut params = Vec::new();
        if !self.check(&TokenKind::Lt) {
            return Ok(params);
        }
        self.advance();
        while !self.check(&TokenKind::Gt) && !self.is_eof() {
            let (name, span) = self.expect_ident("Ожидалось имя параметра типа (например T)")?;
            let bound = if self.check(&TokenKind::Colon) {
                self.advance();
                let (b, _) = self.expect_ident("Ожидалось ограничение ('comparable' или 'numeric')")?;
                Some(b)
            } else {
                None
            };
            params.push(GenericParam { name, bound, span });
            if self.check(&TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(TokenKind::Gt, "Ожидалось '>' после списка параметров типа")?;
        Ok(params)
    }

    fn parse_type(&mut self) -> MlgResult<MlgType> {
        let (name, _span) = self.expect_ident("Ожидалось имя типа")?;
        match name.as_str() {
            "int" => Ok(MlgType::Int),
            "i8" => Ok(MlgType::I8),
            "i16" => Ok(MlgType::I16),
            "i32" => Ok(MlgType::I32),
            "i64" => Ok(MlgType::I64),
            "u8" => Ok(MlgType::U8),
            "u16" => Ok(MlgType::U16),
            "u32" => Ok(MlgType::U32),
            "u64" => Ok(MlgType::U64),
            "float" => Ok(MlgType::Float),
            "double" => Ok(MlgType::Double),
            "bool" => Ok(MlgType::Bool),
            "char" => Ok(MlgType::Char),
            "string" => Ok(MlgType::String),
            "vector2" => Ok(MlgType::Vector2),
            "vector3" => Ok(MlgType::Vector3),
            "matrix" => Ok(MlgType::Matrix),
            "complex" => Ok(MlgType::Complex),
            "ptr" => Ok(MlgType::Ptr),
            "byte" => Ok(MlgType::Byte),
            "void" => Ok(MlgType::Void),
            "bytes" => Ok(MlgType::Bytes),
            "FileHandle" => Ok(MlgType::FileHandle),
            "seal_ref" => Ok(MlgType::FuncRef),
            "fn" => Ok(MlgType::Closure),
            "bigint" => Ok(MlgType::BigInt),
            "ratio" => Ok(MlgType::Ratio),
            "decimal" => Ok(MlgType::Decimal),
            "bitset" => Ok(MlgType::Bitset),
            "any" => Ok(MlgType::Any),
            "array" | "set" | "stack" | "queue" | "deque" | "heap" | "linked_list" => {
                let inner = if self.check(&TokenKind::Lt) {
                    self.advance();
                    let t = self.parse_type()?;
                    self.expect_type_gt(&format!("Ожидалось '>' после '{}<T>'", name))?;
                    t
                } else {
                    MlgType::Any
                };
                match name.as_str() {
                    "array" => Ok(MlgType::Array(Box::new(inner))),
                    "set" => Ok(MlgType::Set(Box::new(inner))),
                    "stack" => Ok(MlgType::Stack(Box::new(inner))),
                    "queue" => Ok(MlgType::Queue(Box::new(inner))),
                    "deque" => Ok(MlgType::Deque(Box::new(inner))),
                    "heap" => Ok(MlgType::Heap(Box::new(inner))),
                    _ => Ok(MlgType::LinkedList(Box::new(inner))),
                }
            }
            "map" | "sorted_map" => {
                let (k, v) = if self.check(&TokenKind::Lt) {
                    self.advance();
                    let k = self.parse_type()?;
                    self.expect(
                        TokenKind::Comma,
                        "Ожидалась ',' между ключом и значением map<K, V>",
                    )?;
                    let v = self.parse_type()?;
                    self.expect_type_gt("Ожидалось '>' после map<K, V>")?;
                    (k, v)
                } else {
                    (MlgType::String, MlgType::Any)
                };
                if name == "sorted_map" {
                    Ok(MlgType::SortedMap(Box::new(k), Box::new(v)))
                } else {
                    Ok(MlgType::Map(Box::new(k), Box::new(v)))
                }
            }
            "option" => {
                self.expect(TokenKind::Lt, "Ожидалось '<' после 'option'")?;
                let inner = self.parse_type()?;
                self.expect_type_gt("Ожидалось '>' после типа option<T>")?;
                Ok(MlgType::Option(Box::new(inner)))
            }
            "result" => {
                self.expect(TokenKind::Lt, "Ожидалось '<' после 'result'")?;
                let ok_t = self.parse_type()?;
                self.expect(TokenKind::Comma, "Ожидалась ',' между типами result<T, E>")?;
                let err_t = self.parse_type()?;
                self.expect_type_gt("Ожидалось '>' после result<T, E>")?;
                Ok(MlgType::Result(Box::new(ok_t), Box::new(err_t)))
            }
            other => Ok(MlgType::Rune(other.to_string())),
        }
    }

    fn parse_params(&mut self, allow_implicit_in: bool) -> MlgResult<Vec<Param>> {
        self.expect(TokenKind::LParen, "Ожидалась '(' для списка параметров")?;
        let mut params = Vec::new();
        while !self.check(&TokenKind::RParen) && !self.is_eof() {
            let mode_tok = self.peek().clone();
            let mode = match mode_tok.kind {
                TokenKind::InMode => {
                    self.advance();
                    ParamMode::In
                }
                TokenKind::RefMode => {
                    self.advance();
                    ParamMode::Ref
                }
                TokenKind::OwnMode => {
                    self.advance();
                    ParamMode::Own
                }
                TokenKind::Ident(_) | TokenKind::Ellipsis if allow_implicit_in => ParamMode::In,
                _ => {
                    return Err(Diagnostic::error(
                        ErrorKind::ParseError,
                        "Каждый параметр требует явный режим ('in', 'ref' или 'own'), например 'in x: double'",
                        mode_tok.span,
                    ));
                }
            };
            let mut is_variadic = false;
            if self.check(&TokenKind::Ellipsis) {
                self.advance();
                is_variadic = true;
            }
            let (name, span) = self.expect_ident("Ожидалось имя параметра")?;
            let ty = if self.check(&TokenKind::Colon) {
                self.advance();
                if self.check(&TokenKind::Ellipsis) {
                    self.advance();
                    is_variadic = true;
                }
                let base = self.parse_type()?;
                if is_variadic {
                    MlgType::Array(Box::new(base))
                } else {
                    base
                }
            } else if allow_implicit_in {
                MlgType::Any
            } else {
                return Err(Diagnostic::error(
                    ErrorKind::ParseError,
                    "Ожидалось ':' после имени параметра",
                    self.peek().span,
                ));
            };
            let default_expr = if self.check(&TokenKind::Assign) {
                self.advance();
                Some(self.parse_expr()?)
            } else {
                None
            };
            params.push(Param {
                mode,
                name,
                ty,
                default_expr,
                is_variadic,
                span,
            });
            if self.check(&TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(TokenKind::RParen, "Ожидалась ')' после списка параметров")?;
        Ok(params)
    }

    fn parse_rune(&mut self) -> MlgResult<RuneDef> {
        let rune_tok = self.expect(TokenKind::Rune, "Ожидалось ключевое слово 'rune'")?;
        let doc = self.doc_for_line(rune_tok.span.line);
        let (name, _) = self.expect_ident("Ожидалось имя класса после 'rune'")?;
        let type_params = self.parse_type_params()?;

        let constructor_params = if self.check(&TokenKind::LParen) {
            self.parse_params(false)?
        } else {
            Vec::new()
        };

        let mut parent = None;
        let mut parent_args = Vec::new();
        if self.check(&TokenKind::Inherits) {
            self.advance();
            let (pname, _) =
                self.expect_ident("Ожидалось имя родительского rune после 'inherits'")?;
            parent = Some(pname);
            if self.check(&TokenKind::LParen) {
                self.advance();
                while !self.check(&TokenKind::RParen) && !self.is_eof() {
                    parent_args.push(self.parse_expr()?);
                    if self.check(&TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(TokenKind::RParen, "Ожидалась ')' после аргументов родителя")?;
            }
        }

        self.expect(TokenKind::LBrace, "Ожидалась '{' для тела rune")?;

        let mut fields = Vec::new();
        let mut invariants = Vec::new();
        let mut methods = Vec::new();

        while !self.check(&TokenKind::RBrace) && !self.is_eof() {
            if self.check(&TokenKind::Invariant) {
                let inv_tok = self.advance();
                self.expect(TokenKind::LParen, "Ожидалась '(' после 'invariant'")?;
                let cond = self.parse_expr()?;
                self.expect(
                    TokenKind::Comma,
                    "Ожидалась ',' перед текстом сообщения invariant",
                )?;
                let msg = match self.peek().kind.clone() {
                    TokenKind::StringLit(s) => {
                        self.advance();
                        s
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            ErrorKind::ParseError,
                            "Ожидался строковый литерал в 'invariant(условие, \"сообщение\")'",
                            self.peek().span,
                        ));
                    }
                };
                self.expect(TokenKind::RParen, "Ожидалась ')' после 'invariant'")?;
                self.expect(TokenKind::Semicolon, "Ожидалась ';' после 'invariant(...)'")?;
                invariants.push(RuneInvariant {
                    condition: cond,
                    message: msg,
                    span: inv_tok.span,
                });
                continue;
            }

            let mut attr_clr = None;
            let mut attr_danger = false;
            let mut attr_test = false;
            while self.check(&TokenKind::AttrOpen) {
                let attrs = self.parse_attribute_block()?;
                if attrs.clearance.is_some() {
                    attr_clr = attrs.clearance;
                }
                if attrs.danger {
                    attr_danger = true;
                }
                if attrs.is_test {
                    attr_test = true;
                }
            }

            let vis = if self.check(&TokenKind::Open) {
                self.advance();
                Visibility::Open
            } else if self.check(&TokenKind::Locked) {
                self.advance();
                Visibility::Locked
            } else if self.check(&TokenKind::Guarded) {
                self.advance();
                Visibility::Guarded
            } else if self.check(&TokenKind::Seal) {
                Visibility::Open
            } else {
                return Err(Diagnostic::error(
                    ErrorKind::ParseError,
                    "Внутри 'rune' каждый член должен начинаться с 'open', 'locked', 'guarded', 'invariant' или 'seal'",
                    self.peek().span,
                ));
            };

            if self.check(&TokenKind::Seal) {
                methods.push(self.parse_seal(vis, attr_clr, attr_danger, attr_test)?);
            } else {
                let mutability = self.parse_mutability()?;
                let (field_name, field_span) = self.expect_ident("Ожидалось имя поля")?;
                self.expect(TokenKind::Colon, "Ожидалось ':' после имени поля")?;
                let ty = self.parse_type()?;
                let mut default_expr = None;
                let mut cost = None;
                let mut mem_tier = None;
                if self.check(&TokenKind::Assign) {
                    self.advance();
                    default_expr = Some(self.parse_expr()?);
                    let (c, m) = self.parse_annotations()?;
                    cost = c;
                    mem_tier = m;
                }
                self.expect(TokenKind::Semicolon, "Ожидалась ';' после объявления поля")?;
                fields.push(RuneField {
                    visibility: vis,
                    mutability,
                    name: field_name,
                    ty,
                    default_expr,
                    cost,
                    mem_tier,
                    span: field_span,
                });
            }
        }

        self.expect(TokenKind::RBrace, "Ожидалась '}' для закрытия тела rune")?;
        self.parse_end_terminator(&name)?;

        Ok(RuneDef {
            name,
            type_params,
            doc,
            constructor_params,
            parent,
            parent_args,
            fields,
            invariants,
            methods,
            span: rune_tok.span,
        })
    }

    fn parse_seal(
        &mut self,
        visibility: Visibility,
        attr_clearance: Option<ClearanceLevel>,
        attr_danger: bool,
        is_test: bool,
    ) -> MlgResult<SealDef> {
        let seal_tok = self.expect(TokenKind::Seal, "Ожидалось 'seal'")?;
        let doc = self.doc_for_line(seal_tok.span.line);
        let mut is_danger = attr_danger;
        let mut danger_clearance = None;
        let mut purity: Option<PurityLevel> = None;
        let mut max_depth: Option<usize> = None;

        if self.check(&TokenKind::Hash) {
            self.advance();
            let (mod_kw, mod_span) = self.expect_ident("Ожидалось 'danger' после 'seal#'")?;
            if mod_kw != "danger" {
                return Err(Diagnostic::error(
                    ErrorKind::ParseError,
                    format!(
                        "Неизвестный модификатор '#{}' - ожидалось '#danger[...]'",
                        mod_kw
                    ),
                    mod_span,
                ));
            }
            is_danger = true;
            self.parse_seal_contract_brackets(
                &mut danger_clearance,
                &mut purity,
                &mut max_depth,
                true,
            )?;
        } else if self.check(&TokenKind::LBracket) {
            self.parse_seal_contract_brackets(
                &mut danger_clearance,
                &mut purity,
                &mut max_depth,
                false,
            )?;
        } else {
            return Err(Diagnostic::error(
                ErrorKind::ParseError,
                "Каждая функция 'seal' требует контракт чистоты и глубины: 'seal[purity: pure|io|sys, depth: N]'",
                self.peek().span,
            ));
        }

        let purity_val = purity.ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::ParseError,
                "В заголовке 'seal[...]' отсутствует обязательное поле 'purity: pure|io|sys'",
                seal_tok.span,
            )
        })?;
        let depth_val = max_depth.ok_or_else(|| {
            Diagnostic::error(
                ErrorKind::ParseError,
                "В заголовке 'seal[...]' отсутствует обязательный лимит глубины 'depth: N'",
                seal_tok.span,
            )
        })?;

        let (name, _) = self.expect_ident("Ожидалось имя функции после 'seal[...]'")?;
        let type_params = self.parse_type_params()?;
        let params = self.parse_params(false)?;
        let return_type = if self.check(&TokenKind::Colon) {
            self.advance();
            self.parse_type()?
        } else {
            MlgType::Void
        };

        let body = self.parse_seal_block()?;
        self.parse_end_terminator(&name)?;

        Ok(SealDef {
            name,
            visibility,
            doc,
            is_test,
            type_params,
            clearance: attr_clearance.or(danger_clearance),
            is_danger,
            danger_clearance,
            purity: purity_val,
            max_depth: depth_val,
            params,
            return_type,
            body,
            span: seal_tok.span,
        })
    }

    fn parse_seal_contract_brackets(
        &mut self,
        danger_clearance: &mut Option<ClearanceLevel>,
        purity: &mut Option<PurityLevel>,
        max_depth: &mut Option<usize>,
        allow_clearance: bool,
    ) -> MlgResult<()> {
        self.expect(TokenKind::LBracket, "Ожидалась '[' в заголовке seal")?;
        while !self.check(&TokenKind::RBracket) && !self.is_eof() {
            let (key, key_span) =
                self.expect_ident("Ожидался ключ контракта ('purity', 'depth' или 'clearance')")?;
            self.expect(TokenKind::Colon, "Ожидалось ':' после ключа контракта")?;
            match key.as_str() {
                "clearance" => {
                    if !allow_clearance {
                        return Err(Diagnostic::error(
                            ErrorKind::ParseError,
                            "Поле 'clearance' внутри скобок требует 'seal#danger[clearance: ...]'",
                            key_span,
                        ));
                    }
                    let (lvl, lvl_sp) =
                        self.expect_ident("Ожидалось 'user', 'kernel' или 'root'")?;
                    *danger_clearance = Some(ClearanceLevel::parse(&lvl).ok_or_else(|| {
                        Diagnostic::error(
                            ErrorKind::ClearanceError,
                            format!("Неверный уровень допуска '{}'", lvl),
                            lvl_sp,
                        )
                    })?);
                }
                "purity" => {
                    let (p, p_sp) = self.expect_ident("Ожидалось 'pure', 'io' или 'sys'")?;
                    *purity = Some(PurityLevel::parse(&p).ok_or_else(|| {
                        Diagnostic::error(
                            ErrorKind::ParseError,
                            format!("Неверная чистота '{}'", p),
                            p_sp,
                        )
                    })?);
                }
                "depth" => {
                    let tok = self.peek().clone();
                    match tok.kind {
                        TokenKind::IntLit(n) if n > 0 => {
                            self.advance();
                            *max_depth = Some(n as usize);
                        }
                        _ => {
                            return Err(Diagnostic::error(
                                ErrorKind::ParseError,
                                "Для 'depth: N' ожидалось положительное целое число",
                                tok.span,
                            ));
                        }
                    }
                }
                other => {
                    return Err(Diagnostic::error(
                        ErrorKind::ParseError,
                        format!("Неизвестный ключ контракта seal '{}'", other),
                        key_span,
                    ));
                }
            }
            if self.check(&TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(
            TokenKind::RBracket,
            "Ожидалась ']' для закрытия контракта seal",
        )?;
        Ok(())
    }

    fn parse_seal_block(&mut self) -> MlgResult<Vec<Stmt>> {
        self.expect(TokenKind::SealOpen, "Ожидалось '<{' для открытия блока")?;
        let mut stmts = Vec::new();
        while !self.check(&TokenKind::SealClose) && !self.is_eof() {
            stmts.push(self.parse_stmt()?);
        }
        self.expect(TokenKind::SealClose, "Ожидалось '}>' для закрытия блока")?;
        Ok(stmts)
    }

    /// Гибкий блок: поддерживает `<{ ... }>` и `{ ... }`.
    fn parse_flex_block(&mut self) -> MlgResult<Vec<Stmt>> {
        if self.check(&TokenKind::SealOpen) {
            self.parse_seal_block()
        } else if self.check(&TokenKind::LBrace) {
            self.advance();
            let mut stmts = Vec::new();
            while !self.check(&TokenKind::RBrace) && !self.is_eof() {
                stmts.push(self.parse_stmt()?);
            }
            self.expect(TokenKind::RBrace, "Ожидалась '}' для закрытия блока")?;
            Ok(stmts)
        } else {
            Err(Diagnostic::error(
                ErrorKind::ParseError,
                "Ожидалось '<{' (или '{') для открытия тела блока",
                self.peek().span,
            ))
        }
    }

    fn parse_annotations(&mut self) -> MlgResult<(Option<u64>, Option<MemoryTier>)> {
        let mut cost = None;
        let mut mem = None;
        loop {
            if self.check(&TokenKind::TildeCost) {
                self.advance();
                self.expect(TokenKind::LParen, "Ожидалась '(' после '~cost'")?;
                let tok = self.peek().clone();
                match tok.kind {
                    TokenKind::IntLit(n) if n > 0 => {
                        self.advance();
                        self.expect(TokenKind::RParen, "Ожидалась ')' после стоимости")?;
                        cost = Some(n as u64);
                    }
                    TokenKind::IntLit(n) => {
                        return Err(Diagnostic::error_with_details(
                            "E005",
                            ErrorKind::MissingCostAnnotation,
                            format!(
                                "~cost(N) обязан быть положительным целым числом > 0, получено {}",
                                n
                            ),
                            "Укажите положительную стоимость, например ~cost(1).",
                            tok.span,
                        ));
                    }
                    _ => {
                        return Err(Diagnostic::error_with_details(
                            "E005",
                            ErrorKind::MissingCostAnnotation,
                            "Внутри '~cost(N)' ожидалось положительное целое число",
                            "Пример: ~cost(1).",
                            tok.span,
                        ));
                    }
                }
            } else if self.check(&TokenKind::TildeMem) {
                self.advance();
                self.expect(TokenKind::LParen, "Ожидалась '(' после '~mem'")?;
                let (tier_str, tier_span) =
                    self.expect_ident("Внутри '~mem(...)' ожидалось 'stack', 'heap' или 'arena'")?;
                let tier = MemoryTier::parse(&tier_str).ok_or_else(|| {
                    Diagnostic::error_with_details(
                        "E008",
                        ErrorKind::MemoryTierError,
                        format!(
                            "Неверный уровень памяти '{}': допустимы 'stack', 'heap' или 'arena'",
                            tier_str
                        ),
                        "Используйте ~mem(stack) для примитивов, ~mem(heap) для строк/коллекций/rune, ~mem(arena) внутри arena_forge.",
                        tier_span,
                    )
                })?;
                self.expect(TokenKind::RParen, "Ожидалась ')' после уровня памяти")?;
                mem = Some(tier);
            } else {
                break;
            }
        }
        Ok((cost, mem))
    }

    fn parse_stmt(&mut self) -> MlgResult<Stmt> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Const => Ok(Stmt::ConstDecl(self.parse_const(Visibility::Open)?)),
            TokenKind::Enum => Ok(Stmt::EnumDecl(self.parse_enum(Visibility::Open)?)),
            TokenKind::Struct => Ok(Stmt::StructDecl(self.parse_struct(Visibility::Open, false)?)),
            TokenKind::Defer => {
                self.advance();
                let body = if self.check(&TokenKind::SealOpen) || self.check(&TokenKind::LBrace) {
                    let b = self.parse_flex_block()?;
                    if self.check(&TokenKind::Semicolon) {
                        self.advance();
                    }
                    b
                } else {
                    vec![self.parse_stmt()?]
                };
                Ok(Stmt::Defer {
                    body,
                    span: tok.span,
                })
            }
            TokenKind::Unsafe => {
                self.advance();
                let body = self.parse_flex_block()?;
                if self.check(&TokenKind::DoubleColon) {
                    self.parse_end_terminator("unsafe")?;
                }
                Ok(Stmt::Unsafe {
                    body,
                    span: tok.span,
                })
            }
            TokenKind::Label => {
                self.advance();
                let (lbl, _) = self.expect_ident("Ожидалось имя метки после 'label'")?;
                if self.check(&TokenKind::Colon) {
                    self.advance();
                }
                let mut inner = self.parse_stmt()?;
                match &mut inner {
                    Stmt::Loopforge { label, .. } => *label = Some(lbl),
                    _ => {
                        return Err(Diagnostic::error(
                            ErrorKind::ParseError,
                            "Метка 'label <имя>' допустима только перед циклом (loopforge / while / for / loop)",
                            tok.span,
                        ));
                    }
                }
                Ok(inner)
            }
            TokenKind::Open | TokenKind::Locked | TokenKind::Guarded => {
                if matches!(self.peek_at(1).kind, TokenKind::Const) {
                    let vis = self.parse_visibility_kw();
                    return Ok(Stmt::ConstDecl(self.parse_const(vis)?));
                }
                let vis = self.parse_visibility_kw();
                let mutability = self.parse_mutability()?;
                let (name, span) = self.expect_ident("Ожидалось имя переменной")?;
                self.expect(TokenKind::Colon, "Ожидалось ':' после имени переменной")?;
                let ty = self.parse_type()?;
                self.expect(
                    TokenKind::Assign,
                    "Ожидалось ':=' при инициализации переменной",
                )?;
                let expr = self.parse_expr()?;
                let (cost, mem_tier) = self.parse_annotations()?;
                self.expect(
                    TokenKind::Semicolon,
                    "Ожидалась ';' после объявления переменной",
                )?;
                Ok(Stmt::VarDecl {
                    visibility: vis,
                    mutability,
                    name,
                    ty,
                    expr,
                    cost,
                    mem_tier,
                    span,
                })
            }
            TokenKind::Branch => self.parse_branch(),
            TokenKind::If => self.parse_if(),
            TokenKind::While => self.parse_while(None),
            TokenKind::For => self.parse_for(None),
            TokenKind::Loop => self.parse_simple_loop(None),
            TokenKind::Match => self.parse_match(),
            TokenKind::Loopforge => self.parse_loopforge(None),
            TokenKind::ArenaForge => self.parse_arena_forge(),
            TokenKind::ForgeTry => self.parse_forge_try(),
            TokenKind::SealReturn | TokenKind::Return => {
                self.advance();
                let expr = if self.check(&TokenKind::Semicolon) {
                    None
                } else {
                    Some(self.parse_expr()?)
                };
                self.expect(
                    TokenKind::Semicolon,
                    "Ожидалась ';' после возврата значения",
                )?;
                Ok(Stmt::SealReturn {
                    expr,
                    span: tok.span,
                })
            }
            TokenKind::BreakForge | TokenKind::Break => {
                self.advance();
                let label = if let TokenKind::Ident(s) = &self.peek().kind {
                    let l = s.clone();
                    self.advance();
                    Some(l)
                } else {
                    None
                };
                self.expect(
                    TokenKind::Semicolon,
                    "Ожидалась ';' после break / break_forge",
                )?;
                Ok(Stmt::BreakForge {
                    label,
                    span: tok.span,
                })
            }
            TokenKind::ContinueForge | TokenKind::Continue => {
                self.advance();
                let label = if let TokenKind::Ident(s) = &self.peek().kind {
                    let l = s.clone();
                    self.advance();
                    Some(l)
                } else {
                    None
                };
                self.expect(
                    TokenKind::Semicolon,
                    "Ожидалась ';' после continue / continue_forge",
                )?;
                Ok(Stmt::ContinueForge {
                    label,
                    span: tok.span,
                })
            }
            TokenKind::RaiseFault => {
                self.advance();
                let (err_type, _) = self.expect_ident("Ожидался тип ошибки после 'raise_fault'")?;
                self.expect(TokenKind::LParen, "Ожидалась '(' после типа ошибки")?;
                let message = self.parse_expr()?;
                self.expect(TokenKind::RParen, "Ожидалась ')' после сообщения ошибки")?;
                self.expect(TokenKind::Semicolon, "Ожидалась ';' после 'raise_fault'")?;
                Ok(Stmt::RaiseFault {
                    error_type: err_type,
                    message,
                    span: tok.span,
                })
            }
            TokenKind::Prove => {
                self.advance();
                self.expect(TokenKind::LParen, "Ожидалась '(' после 'prove'")?;
                let condition = self.parse_expr()?;
                self.expect(TokenKind::Comma, "Ожидалась ',' перед сообщением prove")?;
                let message = match self.peek().kind.clone() {
                    TokenKind::StringLit(s) => {
                        self.advance();
                        s
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            ErrorKind::ParseError,
                            "В 'prove(условие, \"сообщение\")' ожидался строковый литерал",
                            self.peek().span,
                        ));
                    }
                };
                self.expect(TokenKind::RParen, "Ожидалась ')' после 'prove'")?;
                self.expect(TokenKind::Semicolon, "Ожидалась ';' после 'prove(...)'")?;
                Ok(Stmt::Prove {
                    condition,
                    message,
                    span: tok.span,
                })
            }
            _ => {
                let expr = self.parse_expr()?;
                if self.check(&TokenKind::Assign) {
                    self.advance();
                    let rhs = self.parse_expr()?;
                    self.expect(TokenKind::Semicolon, "Ожидалась ';' после присваивания")?;
                    let target = match expr {
                        Expr::Ident(name, _) => AssignTarget::Var(name),
                        Expr::MemberAccess { object, field, .. } => AssignTarget::Member {
                            object: *object,
                            field,
                        },
                        Expr::Index { object, index, .. } => AssignTarget::Index {
                            object: *object,
                            index: *index,
                        },
                        other => {
                            return Err(Diagnostic::error(
                                ErrorKind::ParseError,
                                "Недопустимая цель присваивания слева от ':='",
                                other.span(),
                            ));
                        }
                    };
                    Ok(Stmt::Assign {
                        target,
                        expr: rhs,
                        span: tok.span,
                    })
                } else {
                    self.expect(TokenKind::Semicolon, "Ожидалась ';' в конце инструкции")?;
                    Ok(Stmt::ExprStmt {
                        expr,
                        span: tok.span,
                    })
                }
            }
        }
    }

    fn parse_if(&mut self) -> MlgResult<Stmt> {
        let if_tok = self.expect(TokenKind::If, "Ожидалось 'if'")?;
        let cond = if self.check(&TokenKind::LParen) {
            self.advance();
            let c = self.parse_expr()?;
            self.expect(TokenKind::RParen, "Ожидалась ')' после условия 'if'")?;
            c
        } else {
            self.parse_expr()?
        };
        let then_body = self.parse_flex_block()?;
        let otherwise_body = if self.check(&TokenKind::Else) {
            self.advance();
            if self.check(&TokenKind::If) {
                Some(vec![self.parse_if()?])
            } else {
                Some(self.parse_flex_block()?)
            }
        } else {
            None
        };
        if self.check(&TokenKind::DoubleColon) {
            self.parse_end_terminator("if")?;
        }
        Ok(Stmt::Branch {
            condition: cond,
            then_body,
            otherwise_body,
            span: if_tok.span,
        })
    }

    fn parse_while(&mut self, label: Option<String>) -> MlgResult<Stmt> {
        let tok = self.expect(TokenKind::While, "Ожидалось 'while'")?;
        let condition = if self.check(&TokenKind::LParen) {
            self.advance();
            let c = self.parse_expr()?;
            self.expect(TokenKind::RParen, "Ожидалась ')' после условия 'while'")?;
            c
        } else {
            self.parse_expr()?
        };
        let body = self.parse_flex_block()?;
        if self.check(&TokenKind::DoubleColon) {
            self.parse_end_terminator("while")?;
        }
        Ok(Stmt::Loopforge {
            label,
            kind: LoopKind::Conditioned { condition },
            body,
            span: tok.span,
        })
    }

    fn parse_for(&mut self, label: Option<String>) -> MlgResult<Stmt> {
        let tok = self.expect(TokenKind::For, "Ожидалось 'for'")?;
        let has_paren = self.check(&TokenKind::LParen);
        if has_paren {
            self.advance();
        }
        let (var_name, _) = self.expect_ident("Ожидалось имя переменной цикла 'for'")?;
        let kind = if self.check(&TokenKind::InMode) {
            self.advance();
            let iterable = self.parse_expr()?;
            if has_paren {
                self.expect(TokenKind::RParen, "Ожидалась ')' после 'for (... in ...)'")?;
            }
            LoopKind::Each { var_name, iterable }
        } else {
            self.expect(
                TokenKind::Colon,
                "Ожидалось ':' (для 'for (i: int := ...)') или 'in'",
            )?;
            let var_type = self.parse_type()?;
            self.expect(TokenKind::Assign, "Ожидалось ':=' для начального значения")?;
            let init_expr = self.parse_expr()?;
            let (opt_cost, _) = self.parse_annotations()?;
            self.expect(
                TokenKind::Semicolon,
                "Ожидалась ';' после инициализации 'for'",
            )?;
            let condition = self.parse_expr()?;
            self.expect(TokenKind::Semicolon, "Ожидалась ';' после условия 'for'")?;
            let (step_target, _) = self.expect_ident("Ожидалось имя счётчика шага 'for'")?;
            self.expect(TokenKind::Assign, "Ожидалось ':=' в шаге цикла 'for'")?;
            let step_expr = self.parse_expr()?;
            if has_paren {
                self.expect(TokenKind::RParen, "Ожидалась ')' в заголовке 'for'")?;
            }
            LoopKind::Counted {
                var_name,
                var_type,
                init_expr,
                init_cost: opt_cost.unwrap_or(1),
                condition,
                step_target,
                step_expr,
            }
        };
        let body = self.parse_flex_block()?;
        if self.check(&TokenKind::DoubleColon) {
            self.parse_end_terminator("for")?;
        }
        Ok(Stmt::Loopforge {
            label,
            kind,
            body,
            span: tok.span,
        })
    }

    fn parse_simple_loop(&mut self, label: Option<String>) -> MlgResult<Stmt> {
        let tok = self.expect(TokenKind::Loop, "Ожидалось 'loop'")?;
        let body = self.parse_flex_block()?;
        Ok(Stmt::Loopforge {
            label,
            kind: LoopKind::Infinite,
            body,
            span: tok.span,
        })
    }

    fn parse_match(&mut self) -> MlgResult<Stmt> {
        let tok = self.expect(TokenKind::Match, "Ожидалось 'match'")?;
        let scrutinee = if self.check(&TokenKind::LParen) {
            self.advance();
            let e = self.parse_expr()?;
            self.expect(TokenKind::RParen, "Ожидалась ')' после выражения 'match'")?;
            e
        } else {
            self.parse_expr()?
        };
        let open_is_seal = if self.check(&TokenKind::SealOpen) {
            self.advance();
            true
        } else {
            self.expect(TokenKind::LBrace, "Ожидалось '<{' или '{' для тела 'match'")?;
            false
        };

        let mut arms = Vec::new();
        while !self.check(&TokenKind::SealClose)
            && !self.check(&TokenKind::RBrace)
            && !self.is_eof()
        {
            if self.check(&TokenKind::Case) {
                self.advance();
            }
            let arm_span = self.peek().span;
            let pat = self.parse_match_pattern()?;
            let guard = if self.check(&TokenKind::If) {
                self.advance();
                Some(self.parse_expr()?)
            } else {
                None
            };
            self.expect(
                TokenKind::FatArrow,
                "Ожидалось '=>' после шаблона ветки 'match'",
            )?;
            let body = if self.check(&TokenKind::SealOpen) || self.check(&TokenKind::LBrace) {
                self.parse_flex_block()?
            } else {
                vec![self.parse_stmt()?]
            };
            arms.push(MatchArm {
                pattern: pat,
                guard,
                body,
                span: arm_span,
            });
        }

        if open_is_seal {
            self.expect(TokenKind::SealClose, "Ожидалось '}>' в конце 'match'")?;
        } else {
            self.expect(TokenKind::RBrace, "Ожидалось '}' в конце 'match'")?;
        }
        if self.check(&TokenKind::DoubleColon) {
            self.parse_end_terminator("match")?;
        }
        Ok(Stmt::Match {
            scrutinee,
            arms,
            span: tok.span,
        })
    }

    fn parse_match_pattern(&mut self) -> MlgResult<MatchPattern> {
        let first = self.parse_single_match_pattern()?;
        if !self.check(&TokenKind::Pipe) {
            return Ok(first);
        }
        let mut items = vec![first];
        while self.check(&TokenKind::Pipe) {
            self.advance();
            items.push(self.parse_single_match_pattern()?);
        }
        Ok(MatchPattern::Or(items))
    }

    fn parse_single_match_pattern(&mut self) -> MlgResult<MatchPattern> {
        let tok = self.peek().clone();
        match &tok.kind {
            TokenKind::Ident(s) if s == "_" => {
                self.advance();
                Ok(MatchPattern::Wildcard)
            }
            TokenKind::Ident(s) if s == "None" => {
                self.advance();
                if self.check(&TokenKind::LParen) {
                    self.advance();
                    self.expect(TokenKind::RParen, "Ожидалась ')' после None(")?;
                }
                Ok(MatchPattern::NonePat)
            }
            TokenKind::Ident(s) if matches!(s.as_str(), "Some" | "Ok" | "Err") => {
                let tag = s.clone();
                self.advance();
                self.expect(
                    TokenKind::LParen,
                    &format!("Ожидалась '(' после '{}' в шаблоне match", tag),
                )?;
                let (bind_name, _) = self.expect_ident("Ожидалось имя переменной связывания")?;
                self.expect(TokenKind::RParen, "Ожидалась ')' в шаблоне match")?;
                match tag.as_str() {
                    "Some" => Ok(MatchPattern::SomeBind(bind_name)),
                    "Ok" => Ok(MatchPattern::OkBind(bind_name)),
                    _ => Ok(MatchPattern::ErrBind(bind_name)),
                }
            }
            TokenKind::IntLit(_) | TokenKind::FloatLit { .. } | TokenKind::CharLit(_) => {
                let start = self.parse_primary()?;
                if self.check(&TokenKind::DotDotEq) || self.check(&TokenKind::DotDot) {
                    let inclusive = self.check(&TokenKind::DotDotEq);
                    self.advance();
                    let end = if self.check(&TokenKind::Minus) {
                        let msp = self.advance().span;
                        Expr::Unary {
                            op: UnaryOp::Neg,
                            expr: Box::new(self.parse_primary()?),
                            span: msp,
                        }
                    } else {
                        self.parse_primary()?
                    };
                    Ok(MatchPattern::Range {
                        start,
                        end,
                        inclusive,
                    })
                } else {
                    Ok(MatchPattern::Literal(start))
                }
            }
            TokenKind::Minus => {
                self.advance();
                let inner = self.parse_primary()?;
                let start = Expr::Unary {
                    op: UnaryOp::Neg,
                    expr: Box::new(inner),
                    span: tok.span,
                };
                if self.check(&TokenKind::DotDotEq) || self.check(&TokenKind::DotDot) {
                    let inclusive = self.check(&TokenKind::DotDotEq);
                    self.advance();
                    let end = if self.check(&TokenKind::Minus) {
                        let msp = self.advance().span;
                        Expr::Unary {
                            op: UnaryOp::Neg,
                            expr: Box::new(self.parse_primary()?),
                            span: msp,
                        }
                    } else {
                        self.parse_primary()?
                    };
                    Ok(MatchPattern::Range {
                        start,
                        end,
                        inclusive,
                    })
                } else {
                    Ok(MatchPattern::Literal(start))
                }
            }
            TokenKind::True | TokenKind::False | TokenKind::StringLit(_) => {
                let e = self.parse_primary()?;
                Ok(MatchPattern::Literal(e))
            }
            TokenKind::Ident(name) => {
                let n = name.clone();
                self.advance();
                if self.check(&TokenKind::Dot) || self.check(&TokenKind::DoubleColon) {
                    self.advance();
                    let (vname, _) = self.expect_ident("Ожидалось имя варианта перечисления")?;
                    let mut bindings = Vec::new();
                    if self.check(&TokenKind::LParen) {
                        self.advance();
                        while !self.check(&TokenKind::RParen) && !self.is_eof() {
                            let (b, _) = self.expect_ident("Ожидалось имя привязки варианта")?;
                            bindings.push(b);
                            if self.check(&TokenKind::Comma) {
                                self.advance();
                            } else {
                                break;
                            }
                        }
                        self.expect(TokenKind::RParen, "Ожидалась ')' после полей варианта")?;
                    }
                    Ok(MatchPattern::EnumVariant {
                        enum_name: Some(n),
                        variant: vname,
                        bindings,
                    })
                } else if self.check(&TokenKind::LParen) {
                    self.advance();
                    let mut bindings = Vec::new();
                    while !self.check(&TokenKind::RParen) && !self.is_eof() {
                        let (b, _) = self.expect_ident("Ожидалось имя привязки варианта")?;
                        bindings.push(b);
                        if self.check(&TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect(TokenKind::RParen, "Ожидалась ')' после полей варианта")?;
                    Ok(MatchPattern::EnumVariant {
                        enum_name: None,
                        variant: n,
                        bindings,
                    })
                } else {
                    Ok(MatchPattern::IdentBind(n))
                }
            }
            _ => Err(Diagnostic::error(
                ErrorKind::ParseError,
                format!("Недопустимый шаблон в ветке match: {:?}", tok.kind),
                tok.span,
            )),
        }
    }

    fn parse_arena_forge(&mut self) -> MlgResult<Stmt> {
        let tok = self.expect(TokenKind::ArenaForge, "Ожидалось 'arena_forge'")?;
        let (name, _) = self.expect_ident("Ожидалось имя арены после 'arena_forge'")?;
        let body = self.parse_seal_block()?;
        self.parse_named_terminator("purge", &name)?;
        Ok(Stmt::ArenaForge {
            name,
            body,
            span: tok.span,
        })
    }

    fn parse_branch(&mut self) -> MlgResult<Stmt> {
        let br_tok = self.expect(TokenKind::Branch, "Ожидалось 'branch'")?;
        self.expect(TokenKind::LParen, "Ожидалась '(' после 'branch'")?;
        let condition = self.parse_expr()?;
        self.expect(
            TokenKind::Colon,
            "Ожидалось ':' после условия branch - синтаксис: 'branch (условие: ... )'",
        )?;

        let mut then_body = Vec::new();
        while !self.check(&TokenKind::RParen) && !self.is_eof() {
            then_body.push(self.parse_stmt()?);
        }
        self.expect(
            TokenKind::RParen,
            "Ожидалась ')' для закрытия тела 'branch'",
        )?;

        let otherwise_body = if self.check(&TokenKind::Otherwise) {
            self.advance();
            self.expect(TokenKind::LParen, "Ожидалась '(' после 'otherwise'")?;
            let mut body = Vec::new();
            while !self.check(&TokenKind::RParen) && !self.is_eof() {
                body.push(self.parse_stmt()?);
            }
            self.expect(
                TokenKind::RParen,
                "Ожидалась ')' для закрытия тела 'otherwise'",
            )?;
            Some(body)
        } else {
            None
        };

        self.parse_end_terminator("branch")?;

        Ok(Stmt::Branch {
            condition,
            then_body,
            otherwise_body,
            span: br_tok.span,
        })
    }

    fn parse_loopforge(&mut self, label: Option<String>) -> MlgResult<Stmt> {
        let lf_tok = self.expect(TokenKind::Loopforge, "Ожидалось 'loopforge'")?;
        self.expect(
            TokenKind::Hash,
            "Ожидался модификатор '#' после 'loopforge'",
        )?;
        let (mode, mode_span) =
            self.expect_ident("Ожидался режим цикла ('counted', 'conditioned' или 'infinite')")?;

        let kind = match mode.as_str() {
            "counted" => {
                self.expect(TokenKind::LParen, "Ожидалась '(' после 'loopforge#counted'")?;
                let (var_name, _) =
                    self.expect_ident("Ожидалось имя счётчика в loopforge#counted")?;
                self.expect(TokenKind::Colon, "Ожидалось ':' после имени счётчика")?;
                let var_type = self.parse_type()?;
                self.expect(
                    TokenKind::Assign,
                    "Ожидалось ':=' в инициализаторе loopforge#counted",
                )?;
                let init_expr = self.parse_expr()?;
                let (opt_cost, _) = self.parse_annotations()?;
                let init_cost = opt_cost.unwrap_or(1);
                self.expect(
                    TokenKind::Semicolon,
                    "Ожидалась ';' после инициализации loopforge#counted",
                )?;

                let condition = self.parse_expr()?;
                self.expect(
                    TokenKind::Semicolon,
                    "Ожидалась ';' после условия loopforge#counted",
                )?;

                let (step_target, _) =
                    self.expect_ident("Ожидалось имя переменной шага loopforge#counted")?;
                self.expect(TokenKind::Assign, "Ожидалось ':=' в шаге loopforge#counted")?;
                let step_expr = self.parse_expr()?;
                self.expect(
                    TokenKind::RParen,
                    "Ожидалась ')' в заголовке 'loopforge#counted(...)'",
                )?;

                LoopKind::Counted {
                    var_name,
                    var_type,
                    init_expr,
                    init_cost,
                    condition,
                    step_target,
                    step_expr,
                }
            }
            "conditioned" => {
                self.expect(
                    TokenKind::LParen,
                    "Ожидалась '(' после 'loopforge#conditioned'",
                )?;
                let condition = self.parse_expr()?;
                self.expect(
                    TokenKind::RParen,
                    "Ожидалась ')' после условия 'loopforge#conditioned(...)'",
                )?;
                LoopKind::Conditioned { condition }
            }
            "infinite" => LoopKind::Infinite,
            other => {
                return Err(Diagnostic::error(
                    ErrorKind::ParseError,
                    format!(
                        "Неизвестный режим loopforge '#{}' - ожидалось 'counted', 'conditioned' или 'infinite'",
                        other
                    ),
                    mode_span,
                ));
            }
        };

        let body = self.parse_seal_block()?;
        self.parse_end_terminator("loopforge")?;

        Ok(Stmt::Loopforge {
            label,
            kind,
            body,
            span: lf_tok.span,
        })
    }

    fn parse_forge_try(&mut self) -> MlgResult<Stmt> {
        let try_tok = self.expect(TokenKind::ForgeTry, "Ожидалось 'forge_try'")?;
        let try_body = self.parse_seal_block()?;
        let mut faults = Vec::new();
        let mut finally_body = None;
        let mut has_seal_err = false;

        while self.check(&TokenKind::DoubleColon) {
            let next_ident = match &self.peek_at(1).kind {
                TokenKind::Ident(s) => s.clone(),
                _ => break,
            };

            if next_ident == "fault" {
                let dc_span = self.peek().span;
                self.advance();
                self.advance();
                self.expect(TokenKind::LParen, "Ожидалась '(' после '::fault'")?;
                let (var_name, _) = self.expect_ident("Ожидалось имя переменной ошибки")?;
                self.expect(TokenKind::Colon, "Ожидалось ':' после переменной ошибки")?;
                let (error_type, _) = self.expect_ident("Ожидался тип перехватываемой ошибки")?;
                self.expect(TokenKind::RParen, "Ожидалась ')' после объявления fault")?;
                let body = self.parse_seal_block()?;
                faults.push(FaultClause {
                    var_name,
                    error_type,
                    body,
                    span: dc_span,
                });
            } else if next_ident == "finally_forge" {
                self.advance();
                self.advance();
                finally_body = Some(self.parse_seal_block()?);
            } else if next_ident == "seal_err" {
                self.advance();
                self.advance();
                self.expect(TokenKind::Semicolon, "Ожидалась ';' после '::seal_err'")?;
                has_seal_err = true;
                break;
            } else {
                break;
            }
        }

        if faults.is_empty() {
            return Err(Diagnostic::error(
                ErrorKind::ParseError,
                "'forge_try' требует хотя бы один обработчик '::fault(e: ТипОшибки) <{ ... }>'",
                try_tok.span,
            ));
        }

        Ok(Stmt::ForgeTry {
            try_body,
            faults,
            finally_body,
            has_seal_err,
            span: try_tok.span,
        })
    }

    fn parse_expr(&mut self) -> MlgResult<Expr> {
        self.parse_range()
    }

    fn parse_range(&mut self) -> MlgResult<Expr> {
        let left = self.parse_pipeline()?;
        if self.check(&TokenKind::DotDotEq) || self.check(&TokenKind::DotDot) {
            let sp = self.peek().span;
            let inclusive = self.check(&TokenKind::DotDotEq);
            self.advance();
            let right = self.parse_pipeline()?;
            return Ok(Expr::RangeExpr {
                start: Box::new(left),
                end: Box::new(right),
                inclusive,
                span: sp,
            });
        }
        Ok(left)
    }

    fn parse_pipeline(&mut self) -> MlgResult<Expr> {
        let mut left = self.parse_or()?;
        while self.check(&TokenKind::PipeArrow) {
            let sp = self.advance().span;
            let (target_fn, _) = self.expect_ident("Ожидалось имя функции после '|>'")?;
            let extra_args = if self.check(&TokenKind::LParen) {
                self.parse_arg_list()?
            } else {
                Vec::new()
            };
            left = Expr::Pipeline {
                value: Box::new(left),
                target_fn,
                extra_args,
                span: sp,
            };
        }
        Ok(left)
    }

    fn parse_or(&mut self) -> MlgResult<Expr> {
        let mut left = self.parse_and()?;
        while self.check(&TokenKind::OrOr) {
            let sp = self.advance().span;
            let right = self.parse_and()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinOp::Or,
                right: Box::new(right),
                span: sp,
            };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> MlgResult<Expr> {
        let mut left = self.parse_bitor()?;
        while self.check(&TokenKind::AndAnd) {
            let sp = self.advance().span;
            let right = self.parse_bitor()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinOp::And,
                right: Box::new(right),
                span: sp,
            };
        }
        Ok(left)
    }

    fn parse_bitor(&mut self) -> MlgResult<Expr> {
        let mut left = self.parse_bitxor()?;
        while self.check(&TokenKind::Pipe) {
            let sp = self.advance().span;
            let right = self.parse_bitxor()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinOp::BitOr,
                right: Box::new(right),
                span: sp,
            };
        }
        Ok(left)
    }

    fn parse_bitxor(&mut self) -> MlgResult<Expr> {
        let mut left = self.parse_bitand()?;
        while self.check(&TokenKind::Caret) {
            let sp = self.advance().span;
            let right = self.parse_bitand()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinOp::BitXor,
                right: Box::new(right),
                span: sp,
            };
        }
        Ok(left)
    }

    fn parse_bitand(&mut self) -> MlgResult<Expr> {
        let mut left = self.parse_equality()?;
        while self.check(&TokenKind::Amp) {
            let sp = self.advance().span;
            let right = self.parse_equality()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinOp::BitAnd,
                right: Box::new(right),
                span: sp,
            };
        }
        Ok(left)
    }

    fn parse_equality(&mut self) -> MlgResult<Expr> {
        let mut left = self.parse_comparison()?;
        while matches!(self.peek().kind, TokenKind::EqEq | TokenKind::BangEq) {
            let tok = self.advance();
            let op = if matches!(tok.kind, TokenKind::EqEq) {
                BinOp::Eq
            } else {
                BinOp::Ne
            };
            let right = self.parse_comparison()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
                span: tok.span,
            };
        }
        Ok(left)
    }

    fn parse_comparison(&mut self) -> MlgResult<Expr> {
        let mut left = self.parse_shift()?;
        while matches!(
            self.peek().kind,
            TokenKind::Lt | TokenKind::Le | TokenKind::Gt | TokenKind::Ge
        ) {
            let tok = self.advance();
            let op = match tok.kind {
                TokenKind::Lt => BinOp::Lt,
                TokenKind::Le => BinOp::Le,
                TokenKind::Gt => BinOp::Gt,
                TokenKind::Ge => BinOp::Ge,
                _ => BinOp::Lt,
            };
            let right = self.parse_shift()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
                span: tok.span,
            };
        }
        Ok(left)
    }

    fn parse_shift(&mut self) -> MlgResult<Expr> {
        let mut left = self.parse_term()?;
        while matches!(self.peek().kind, TokenKind::Shl | TokenKind::Shr) {
            let tok = self.advance();
            let op = if matches!(tok.kind, TokenKind::Shl) {
                BinOp::Shl
            } else {
                BinOp::Shr
            };
            let right = self.parse_term()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
                span: tok.span,
            };
        }
        Ok(left)
    }

    fn parse_term(&mut self) -> MlgResult<Expr> {
        let mut left = self.parse_factor()?;
        while matches!(self.peek().kind, TokenKind::Plus | TokenKind::Minus) {
            let tok = self.advance();
            let op = if matches!(tok.kind, TokenKind::Plus) {
                BinOp::Add
            } else {
                BinOp::Sub
            };
            let right = self.parse_factor()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
                span: tok.span,
            };
        }
        Ok(left)
    }

    fn parse_factor(&mut self) -> MlgResult<Expr> {
        let mut left = self.parse_unary()?;
        while matches!(
            self.peek().kind,
            TokenKind::Star | TokenKind::Slash | TokenKind::Percent
        ) {
            let tok = self.advance();
            let op = match tok.kind {
                TokenKind::Star => BinOp::Mul,
                TokenKind::Slash => BinOp::Div,
                TokenKind::Percent => BinOp::Mod,
                _ => BinOp::Mul,
            };
            let right = self.parse_unary()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
                span: tok.span,
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> MlgResult<Expr> {
        if matches!(
            self.peek().kind,
            TokenKind::Minus | TokenKind::Bang | TokenKind::Tilde
        ) {
            let tok = self.advance();
            let op = match tok.kind {
                TokenKind::Minus => UnaryOp::Neg,
                TokenKind::Bang => UnaryOp::Not,
                _ => UnaryOp::BitNot,
            };
            let expr = self.parse_unary()?;
            return Ok(Expr::Unary {
                op,
                expr: Box::new(expr),
                span: tok.span,
            });
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> MlgResult<Expr> {
        let mut expr = self.parse_primary()?;
        loop {
            if self.check(&TokenKind::MethodArrow) || self.check(&TokenKind::Dot) {
                let arrow_span = self.advance().span;
                let (member, _) =
                    self.expect_member_ident("Ожидалось имя метода или поля после '.' или '->>'")?;
                if self.check(&TokenKind::LParen) {
                    let args = self.parse_arg_list()?;
                    expr = Expr::MethodCall {
                        object: Box::new(expr),
                        method: member,
                        args,
                        span: arrow_span,
                    };
                } else {
                    expr = Expr::MemberAccess {
                        object: Box::new(expr),
                        field: member,
                        span: arrow_span,
                    };
                }
            } else if self.check(&TokenKind::LBracket) {
                let br_span = self.advance().span;
                if self.check(&TokenKind::DotDot) {
                    self.advance();
                    let end = if self.check(&TokenKind::RBracket) {
                        None
                    } else {
                        Some(Box::new(self.parse_expr()?))
                    };
                    self.expect(TokenKind::RBracket, "Ожидалась ']' в конце среза '[..]'")?;
                    expr = Expr::Slice {
                        object: Box::new(expr),
                        start: None,
                        end,
                        span: br_span,
                    };
                } else {
                    let idx = self.parse_expr()?;
                    if self.check(&TokenKind::DotDot) {
                        self.advance();
                        let end = if self.check(&TokenKind::RBracket) {
                            None
                        } else {
                            Some(Box::new(self.parse_expr()?))
                        };
                        self.expect(TokenKind::RBracket, "Ожидалась ']' в конце среза")?;
                        expr = Expr::Slice {
                            object: Box::new(expr),
                            start: Some(Box::new(idx)),
                            end,
                            span: br_span,
                        };
                    } else {
                        self.expect(
                            TokenKind::RBracket,
                            "Ожидалась ']' после индексного выражения",
                        )?;
                        expr = Expr::Index {
                            object: Box::new(expr),
                            index: Box::new(idx),
                            span: br_span,
                        };
                    }
                }
            } else if self.check(&TokenKind::Question) {
                let q_span = self.advance().span;
                expr = Expr::TryProp {
                    expr: Box::new(expr),
                    span: q_span,
                };
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_arg_list(&mut self) -> MlgResult<Vec<Expr>> {
        self.expect(TokenKind::LParen, "Ожидалась '(' для списка аргументов")?;
        let mut args = Vec::new();
        while !self.check(&TokenKind::RParen) && !self.is_eof() {
            if let TokenKind::Ident(arg_name) = self.peek().kind.clone() {
                if matches!(self.peek_at(1).kind, TokenKind::Colon) {
                    let nsp = self.advance().span;
                    self.advance();
                    let val = self.parse_expr()?;
                    args.push(Expr::NamedArg {
                        name: arg_name,
                        value: Box::new(val),
                        span: nsp,
                    });
                    if self.check(&TokenKind::Comma) {
                        self.advance();
                        continue;
                    } else {
                        break;
                    }
                }
            }
            args.push(self.parse_expr()?);
            if self.check(&TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(TokenKind::RParen, "Ожидалась ')' после аргументов")?;
        Ok(args)
    }

    fn looks_like_lambda(&self) -> bool {
        if !self.check(&TokenKind::LParen) {
            return false;
        }
        let mut depth = 0usize;
        let mut i = self.pos;
        while let Some(t) = self.tokens.get(i) {
            match t.kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        let next1 = self.tokens.get(i + 1).map(|x| &x.kind);
                        if matches!(next1, Some(TokenKind::FatArrow)) {
                            return true;
                        }
                        if matches!(next1, Some(TokenKind::Colon)) {
                            let mut j = i + 2;
                            while let Some(tt) = self.tokens.get(j) {
                                if matches!(tt.kind, TokenKind::FatArrow) {
                                    return true;
                                }
                                if matches!(
                                    tt.kind,
                                    TokenKind::Semicolon | TokenKind::Eof | TokenKind::RParen
                                ) {
                                    return false;
                                }
                                j += 1;
                            }
                        }
                        return false;
                    }
                }
                TokenKind::Eof => return false,
                _ => {}
            }
            i += 1;
        }
        false
    }

    fn parse_primary(&mut self) -> MlgResult<Expr> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::IntLit(v) => {
                self.advance();
                Ok(Expr::Int(v, tok.span))
            }
            TokenKind::FloatLit { value, .. } => {
                self.advance();
                Ok(Expr::Float(value, tok.span))
            }
            TokenKind::True => {
                self.advance();
                Ok(Expr::Bool(true, tok.span))
            }
            TokenKind::False => {
                self.advance();
                Ok(Expr::Bool(false, tok.span))
            }
            TokenKind::CharLit(c) => {
                self.advance();
                Ok(Expr::Char(c, tok.span))
            }
            TokenKind::StringLit(s) => {
                self.advance();
                Ok(Expr::String(s, tok.span))
            }
            TokenKind::SelfKw => {
                self.advance();
                Ok(Expr::SelfRef(tok.span))
            }
            TokenKind::Cast => {
                self.advance();
                self.expect(TokenKind::Lt, "Ожидалось '<' после 'cast'")?;
                let target_type = self.parse_type()?;
                self.expect(TokenKind::Gt, "Ожидалось '>' после целевого типа cast")?;
                self.expect(
                    TokenKind::LParen,
                    "Ожидалась '(' вокруг выражения в 'cast<T>(expr)'",
                )?;
                let expr = self.parse_expr()?;
                self.expect(
                    TokenKind::RParen,
                    "Ожидалась ')' для закрытия 'cast<T>(expr)'",
                )?;
                Ok(Expr::Cast {
                    target_type,
                    expr: Box::new(expr),
                    span: tok.span,
                })
            }
            TokenKind::Forge => {
                self.advance();
                let (type_name, _) =
                    self.expect_ident("Ожидалось имя класса rune или struct после 'forge'")?;
                let args = self.parse_arg_list()?;
                Ok(Expr::Construct {
                    type_name,
                    args,
                    span: tok.span,
                })
            }
            TokenKind::Ident(name) => {
                self.advance();
                // Разбор обобщённого вызова foo<int>(x) или конструктора/варианта Enum::Variant(...)
                if self.check(&TokenKind::DoubleColon) {
                    self.advance();
                    let (vname, _) = self.expect_ident("Ожидалось имя члена после '::'")?;
                    let full_name = format!("{}::{}", name, vname);
                    if self.check(&TokenKind::LParen) {
                        let args = self.parse_arg_list()?;
                        return Ok(Expr::Call {
                            callee: full_name,
                            args,
                            span: tok.span,
                        });
                    }
                    return Ok(Expr::Ident(full_name, tok.span));
                }
                if self.check(&TokenKind::LParen) {
                    let args = self.parse_arg_list()?;
                    Ok(Expr::Call {
                        callee: name,
                        args,
                        span: tok.span,
                    })
                } else {
                    Ok(Expr::Ident(name, tok.span))
                }
            }
            TokenKind::LParen => {
                if self.looks_like_lambda() {
                    let params = self.parse_params(true)?;
                    let return_type = if self.check(&TokenKind::Colon) {
                        self.advance();
                        Some(self.parse_type()?)
                    } else {
                        None
                    };
                    self.expect(TokenKind::FatArrow, "Ожидалось '=>' в лямбда-выражении")?;
                    if self.check(&TokenKind::SealOpen) || self.check(&TokenKind::LBrace) {
                        let body = self.parse_flex_block()?;
                        Ok(Expr::Lambda {
                            params,
                            return_type,
                            body,
                            expr_body: None,
                            span: tok.span,
                        })
                    } else {
                        let e = self.parse_expr()?;
                        Ok(Expr::Lambda {
                            params,
                            return_type,
                            body: Vec::new(),
                            expr_body: Some(Box::new(e)),
                            span: tok.span,
                        })
                    }
                } else {
                    self.advance();
                    let inner = self.parse_expr()?;
                    self.expect(TokenKind::RParen, "Ожидалась ')' после выражения в скобках")?;
                    Ok(inner)
                }
            }
            TokenKind::LBracket => {
                self.advance();
                let mut items = Vec::new();
                while !self.check(&TokenKind::RBracket) && !self.is_eof() {
                    items.push(self.parse_expr()?);
                    if self.check(&TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(
                    TokenKind::RBracket,
                    "Ожидалась ']' для закрытия литерала массива",
                )?;
                Ok(Expr::ArrayLit(items, tok.span))
            }
            TokenKind::MapOpen => {
                self.advance();
                let mut entries = Vec::new();
                while !self.check(&TokenKind::RBrace) && !self.is_eof() {
                    let k = self.parse_expr()?;
                    self.expect(
                        TokenKind::Colon,
                        "Ожидалось ':' между ключом и значением map",
                    )?;
                    let v = self.parse_expr()?;
                    entries.push((k, v));
                    if self.check(&TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(
                    TokenKind::RBrace,
                    "Ожидалась '}' для закрытия литерала map #{ ... }",
                )?;
                Ok(Expr::MapLit(entries, tok.span))
            }
            _ => Err(Diagnostic::error(
                ErrorKind::ParseError,
                format!("Неожиданная лексема {:?} в выражении", tok.kind),
                tok.span,
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;

    #[test]
    fn test_parse_dot_and_arrow_members() {
        let src = r#"
forge::entry["t"];
#[lang(3.0)]
vault<Program@1.0, System@1.0, Time@1.0>::bind;
#[clearance(user)]
#[budget(50)]
open<mut> p: int := 0 ~cost(1) ~mem(stack);
p := obj.x;
obj.x := 10;
obj.move(1, 2);
"#;
        let toks = tokenize(src).unwrap();
        let mut parser = Parser::new(toks);
        let prog = parser.parse_program().unwrap();
        assert_eq!(prog.bindings.len(), 3);
        assert!(matches!(
            &prog.items[1],
            TopLevelItem::Stmt(Stmt::Assign {
                expr: Expr::MemberAccess { field, .. },
                ..
            }) if field == "x"
        ));
        assert!(matches!(
            &prog.items[2],
            TopLevelItem::Stmt(Stmt::Assign {
                target: AssignTarget::Member { field, .. },
                ..
            }) if field == "x"
        ));
    }

    #[test]
    fn test_parse_v33_constructs() {
        let src = r#"
forge::entry["v33"];
#[lang(3.3)]
vault<Program@1.0, System@1.0, Hash@1.0>::bind;
#[clearance(user)]
#[budget(100)]
open enum Status { Ok = 200, Missing(msg: string) }
open struct Point { x: int; y: int; }
open const LIMIT: int := 42;
open<imm> f: fn := (x: int) => x * 2 ~cost(1) ~mem(stack);
"#;
        let toks = tokenize(src).unwrap();
        let mut parser = Parser::new(toks);
        let prog = parser.parse_program().unwrap();
        assert!(matches!(&prog.items[0], TopLevelItem::Enum(e) if e.name == "Status"));
        assert!(matches!(&prog.items[1], TopLevelItem::Struct(s) if s.name == "Point"));
        assert!(matches!(&prog.items[2], TopLevelItem::Const(c) if c.name == "LIMIT"));
    }
}
