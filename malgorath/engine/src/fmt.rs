/// Детерминированный форматировщик исходного кода Malgorath (`.mlg`).
/// Сохраняет комментарии (`//`, `///`, `/* ... */`), строковые/символьные литералы,
/// нормализует отступы (4 пробела) для блоков `<{ ... }>` и `{ ... }` и пробелы вокруг операторов.
pub fn format_malgorath_source(source: &str) -> String {
    let mut out = String::with_capacity(source.len() + 64);
    let mut indent: usize = 0;
    let mut prev_blank = false;

    for raw_line in source.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            if !out.is_empty() && !prev_blank {
                out.push('\n');
                prev_blank = true;
            }
            continue;
        }
        prev_blank = false;

        // Определяем закрывающие скобки в начале строки, чтобы уменьшить отступ до вывода строки
        let leading_closes = count_leading_closes(trimmed);
        let effective_indent = indent.saturating_sub(leading_closes);

        for _ in 0..effective_indent {
            out.push_str("    ");
        }

        let formatted_line = normalize_line_spacing(trimmed);
        out.push_str(&formatted_line);
        out.push('\n');

        // Пересчитываем изменение глубины блоков по строке (без учёта строк и комментариев)
        let (opens, closes) = count_block_delimiters(trimmed);
        let after_leading_closes = closes.saturating_sub(leading_closes);
        indent = effective_indent.saturating_add(opens).saturating_sub(after_leading_closes);
    }

    // Убираем лишние пустые строки в конце, оставляя ровно один завершающий '\n'
    while out.ends_with("\n\n") {
        out.pop();
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn count_leading_closes(trimmed: &str) -> usize {
    if trimmed.starts_with("}>") || trimmed.starts_with('}') {
        1
    } else {
        0
    }
}

fn count_block_delimiters(line: &str) -> (usize, usize) {
    let chars: Vec<char> = line.chars().collect();
    let len = chars.len();
    let mut i = 0;
    let mut opens = 0usize;
    let mut closes = 0usize;
    let mut in_str = false;
    let mut in_char = false;

    while i < len {
        let ch = chars[i];
        if in_str {
            if ch == '\\' {
                i += 2;
                continue;
            }
            if ch == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if in_char {
            if ch == '\\' {
                i += 2;
                continue;
            }
            if ch == '\'' {
                in_char = false;
            }
            i += 1;
            continue;
        }
        if ch == '/' && i + 1 < len && chars[i + 1] == '/' {
            break;
        }
        if ch == '"' {
            in_str = true;
            i += 1;
            continue;
        }
        if ch == '\'' {
            in_char = true;
            i += 1;
            continue;
        }
        if ch == '<' && i + 1 < len && chars[i + 1] == '{' {
            opens += 1;
            i += 2;
            continue;
        }
        if ch == '}' && i + 1 < len && chars[i + 1] == '>' {
            closes += 1;
            i += 2;
            continue;
        }
        if ch == '#' && i + 1 < len && chars[i + 1] == '{' {
            // Литерал map #{ ... }
            opens += 1;
            i += 2;
            continue;
        }
        if ch == '{' {
            opens += 1;
        } else if ch == '}' {
            closes += 1;
        }
        i += 1;
    }

    (opens, closes)
}

fn normalize_line_spacing(line: &str) -> String {
    // Для комментариев и атрибутов не меняем внутреннюю пунктуацию
    if line.starts_with("//") || line.starts_with("/*") || line.starts_with("#[") {
        return line.to_string();
    }
    let chars: Vec<char> = line.chars().collect();
    let len = chars.len();
    let mut res = String::with_capacity(line.len() + 8);
    let mut i = 0;
    let mut in_str = false;
    let mut in_char = false;

    while i < len {
        let ch = chars[i];
        if in_str {
            res.push(ch);
            if ch == '\\' && i + 1 < len {
                res.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if ch == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if in_char {
            res.push(ch);
            if ch == '\\' && i + 1 < len {
                res.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if ch == '\'' {
                in_char = false;
            }
            i += 1;
            continue;
        }
        if ch == '/' && i + 1 < len && chars[i + 1] == '/' {
            if !res.is_empty() && !res.ends_with(' ') {
                res.push(' ');
            }
            for c in &chars[i..] {
                res.push(*c);
            }
            break;
        }
        if ch == '"' {
            in_str = true;
            res.push(ch);
            i += 1;
            continue;
        }
        if ch == '\'' {
            in_char = true;
            res.push(ch);
            i += 1;
            continue;
        }

        // Схлопываем множественные пробелы/табы вне строк
        if ch.is_whitespace() {
            if !res.is_empty() && !res.ends_with(' ') {
                res.push(' ');
            }
            i += 1;
            continue;
        }

        // Оператор ->> без пробелов вокруг
        if ch == '-' && i + 2 < len && chars[i + 1] == '>' && chars[i + 2] == '>' {
            while res.ends_with(' ') {
                res.pop();
            }
            res.push_str("->>");
            i += 3;
            while i < len && chars[i].is_whitespace() {
                i += 1;
            }
            continue;
        }

        // Оператор := с одиночными пробелами
        if ch == ':' && i + 1 < len && chars[i + 1] == '=' {
            if !res.is_empty() && !res.ends_with(' ') {
                res.push(' ');
            }
            res.push_str(":= ");
            i += 2;
            while i < len && chars[i].is_whitespace() {
                i += 1;
            }
            continue;
        }

        // Оператор => и |> с одиночными пробелами
        if (ch == '=' && i + 1 < len && chars[i + 1] == '>')
            || (ch == '|' && i + 1 < len && chars[i + 1] == '>')
        {
            if !res.is_empty() && !res.ends_with(' ') {
                res.push(' ');
            }
            res.push(ch);
            res.push('>');
            res.push(' ');
            i += 2;
            while i < len && chars[i].is_whitespace() {
                i += 1;
            }
            continue;
        }

        // Пробел после запятой
        if ch == ',' {
            while res.ends_with(' ') {
                res.pop();
            }
            res.push(',');
            if i + 1 < len && chars[i + 1] != ')' && chars[i + 1] != ']' {
                res.push(' ');
            }
            i += 1;
            while i < len && chars[i].is_whitespace() {
                i += 1;
            }
            continue;
        }

        res.push(ch);
        i += 1;
    }

    res.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_indentation_and_operators() {
        let src = "forge::entry[\"fmt\"];\n#[lang(3.3)]\nvault<Program@1.0>::bind;\nopen seal test(): void ~pure <{\nopen<imm> x:int:=1+2;\nConsole->>print(x);\n}>\n";
        let formatted = format_malgorath_source(src);
        assert!(formatted.contains("    open<imm> x:int := 1+2;"));
        assert!(formatted.contains("    Console->>print(x);"));
        assert!(formatted.ends_with("}>\n"));
    }
}
