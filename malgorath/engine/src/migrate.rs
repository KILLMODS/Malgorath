/// Инструмент миграции исходных файлов Malgorath v2.0 / v3.0 / v3.1 / v3.2 -> v3.3 (`malgo-raf --migrate`).
pub fn migrate_v2_to_v3(source: &str) -> (String, Vec<String>) {
    let mut changes = Vec::new();
    let mut lines: Vec<String> = source.lines().map(|l| l.to_string()).collect();

    let has_lang = lines.iter().any(|l| l.trim_start().starts_with("#[lang("));

    if !has_lang {
        let insert_idx = lines
            .iter()
            .position(|l| l.trim_start().starts_with("forge::entry"))
            .map(|i| i + 1)
            .unwrap_or(0);
        lines.insert(insert_idx, "#[lang(3.3)]".to_string());
        changes.push("Добавлена директива версии #[lang(3.3)]".to_string());
    } else {
        for line in &mut lines {
            for old in ["2.0", "3.0", "3.1", "3.2"] {
                let pat = format!("#[lang({})]", old);
                if line.contains(&pat) {
                    *line = line.replace(&pat, "#[lang(3.3)]");
                    changes.push(format!("Обновлена директива {} -> #[lang(3.3)]", pat));
                }
            }
        }
    }

    let mut out = lines.join("\n");
    if source.ends_with('\n') && !out.ends_with('\n') {
        out.push('\n');
    }

    if out.contains("System->>println(") {
        out = out.replace("System->>println(", "System->>echoln(");
        changes.push("Заменён устаревший вызов System->>println на System->>echoln".to_string());
    }
    if out.contains("System->>print(") {
        out = out.replace("System->>print(", "System->>echo(");
        changes.push("Заменён устаревший вызов System->>print на System->>echo".to_string());
    }

    (out, changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_migrate_upgrades_to_3_3() {
        let src = "forge::entry[\"demo\"];\n#[lang(3.0)]\nSystem->>println(\"hi\");\n";
        let (out, changes) = migrate_v2_to_v3(src);
        assert!(out.contains("#[lang(3.3)]"));
        assert!(out.contains("System->>echoln(\"hi\");"));
        assert_eq!(changes.len(), 2);
    }
}
