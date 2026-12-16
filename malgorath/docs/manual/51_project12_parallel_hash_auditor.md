# Глава 51. Проект 12: Многопоточный аудитор целостности файлов (`Thread` + `Hash` + `Console`)

**Зачем это нужно:** при проверке тысяч файлов (релизных сборок, конфигураций или резервных копий) однопоточное хеширование работает медленно, а ручная сверка ненадёжна. Построим быструю утилиту-аудитор, которая обходит каталог, распараллеливает вычисление **SHA-256** и **BLAKE3** на все ядра CPU через `Thread->>parallel_map`, строит отчёт в **`Console->>table`** и сохраняет манифест контрольных сумм в JSON.

---

## 51.1. Алгоритм работы аудитора

1. Считывает целевой каталог из аргументов командной строки (или берёт `"examples"` по умолчанию).
2. Получает список файлов через `File->>walk_dir(target)`.
3. Фильтрует только непустые пути и распределяет хеширование по ядрам с помощью `Thread->>parallel_map`.
4. Собирает статистику (количество файлов, общий размер, затраченное время в мс через `Time->>monotonic_ms()`).
5. Выводит красивую таблицу в терминал (`Console->>table`) и сохраняет `audit_manifest.json` (`Data->>write_json_file`).

---

## 51.2. Полный код проекта (`project12_hash_auditor.mlg`)

```malgorath
#[lang(3.4)]
forge::entry ["ParallelHashAuditor"];
vault<Files@1.0, Time@1.0>::bind;
#[clearance(user)]
#[budget(300000)]

seal [purity: io, depth: 8] hash_single_file(in path: string): map
<{
    forge_try
    <{
        <imm> sha: string := Hash->>sha256_file(path) ~cost(5);
        <imm> b3: string := Hash->>blake3_file(path) ~cost(5);
        <imm> st := File->>stat(path) ~cost(2);
        return {
            "path": path,
            "size": st["size"],
            "sha256": sha,
            "blake3": b3,
            "status": "OK"
        }; ~cost(1)
    }>
    forge_catch (err)
    <{
        return {
            "path": path,
            "size": 0,
            "sha256": "-",
            "blake3": "-",
            "status": "ERR: {err}"
        }; ~cost(1)
    }> ::end[forge_try];
}> ::end[hash_single_file];

seal [purity: io, depth: 8] main(): int
<{
    <imm> cli_args := Process->>args() ~cost(1);
    <imm> target_dir: string := branch (cli_args->>len() > 0: cli_args[0]) otherwise ("examples") ~cost(2);

    Console->>set_color("green"); ~cost(1)
    System->>out("Запуск многопоточного аудита каталога '{target_dir}' (ядер CPU: {Thread->>available_parallelism()})"); ~cost(3)
    Console->>reset(); ~cost(1)

    <imm> t0: int := Time->>monotonic_ms() ~cost(1);
    <imm> all_paths := File->>walk_dir(target_dir) ~cost(10);

    // Параллельное хеширование на пуле потоков
    <imm> records := Thread->>parallel_map(all_paths, hash_single_file) ~cost(100);
    <imm> elapsed: int := Time->>monotonic_ms() - t0 ~cost(2);

    <mut> table_rows: array<array<string>> := [] ~cost(1);
    <mut> total_bytes: int := 0 ~cost(1);

    loopforge#each(rec in records)
    <{
        <imm> sz: int := rec["size"] ~cost(1);
        total_bytes := total_bytes + sz; ~cost(1)
        <imm> short_sha: string := Text->>substring(rec["sha256"], 0, 16) ~cost(1);
        table_rows->>push([rec["path"], "{sz}", "{short_sha}...", rec["status"]]); ~cost(2)
    }> ::end[loopforge];

    Console->>table(["Файл", "Байт", "SHA-256 (префикс)", "Статус"], table_rows); ~cost(5)

    // Сохранение полного отчёта в JSON
    <imm> manifest := {
        "directory": target_dir,
        "files_count": records->>len(),
        "total_bytes": total_bytes,
        "elapsed_ms": elapsed,
        "files": records
    } ~cost(2);
    Data->>write_json_file("audit_manifest.json", manifest); ~cost(5)

    System->>out("Готово: {records->>len()} файлов ({total_bytes} байт) проверено за {elapsed} мс."); ~cost(2)
    System->>out("Манифест сохранён в audit_manifest.json"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## Идеи для доработки

1. Добавьте режим `--verify audit_manifest.json`, который считывает прошлый отчёт и проверяет каждый файл через `Hash->>verify_file_sha256`, подсвечивая изменённые или удалённые файлы красным цветом (`Console->>set_color("red")`).
2. Добавьте фильтр расширений (например, проверять только `.mlg` и `.exe`).
3. Выводите итоговую скорость проверки в МБ/сек.
