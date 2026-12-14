use std::collections::HashMap;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct FunctionProfile {
    pub calls: u64,
    pub total_ns: u128,
}

/// Профилировщик выполнения VM (`malgo-raf --profile`).
#[derive(Debug, Default)]
pub struct Profiler {
    pub enabled: bool,
    pub total_instructions: u64,
    pub functions: HashMap<String, FunctionProfile>,
}

impl Profiler {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            total_instructions: 0,
            functions: HashMap::new(),
        }
    }

    pub fn record_step(&mut self) {
        if self.enabled {
            self.total_instructions = self.total_instructions.saturating_add(1);
        }
    }

    pub fn record_call(&mut self, name: &str, elapsed: Duration) {
        if !self.enabled {
            return;
        }
        let entry = self.functions.entry(name.to_string()).or_default();
        entry.calls = entry.calls.saturating_add(1);
        entry.total_ns = entry.total_ns.saturating_add(elapsed.as_nanos());
    }

    pub fn format_report(&self, total_runtime: Duration) -> String {
        let mut out = String::new();
        out.push_str("=== Отчёт профилировщика Malgorath (--profile) ===\n");
        out.push_str(&format!(
            "Общее время: {:.3} мс | Инструкций VM: {}\n",
            total_runtime.as_secs_f64() * 1000.0,
            self.total_instructions
        ));
        let mut rows: Vec<(&String, &FunctionProfile)> = self.functions.iter().collect();
        rows.sort_by(|a, b| b.1.total_ns.cmp(&a.1.total_ns));
        if rows.is_empty() {
            out.push_str("(вызовы функций seal не зафиксированы)\n");
        } else {
            out.push_str(&format!(
                "{:<32} | {:>8} | {:>12}\n",
                "Функция (seal)", "Вызовов", "Время (мс)"
            ));
            out.push_str("----------------------------------------------------------\n");
            for (name, p) in rows {
                out.push_str(&format!(
                    "{:<32} | {:>8} | {:>12.4}\n",
                    name,
                    p.calls,
                    (p.total_ns as f64) / 1_000_000.0
                ));
            }
        }
        out
    }
}
