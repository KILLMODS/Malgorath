# Глава 36. Форматы данных (`Data`) и архивация (`Compress`, `Archive`)

**Зачем это нужно:** конфигурационные файлы, таблицы отчётов, ответы API и резервные копии почти всегда хранятся в JSON, CSV, TOML, INI, XML или YAML, а для экономии места сжимаются в ZIP, GZip или `tar.gz`. В Malgorath 3.4 для этого есть три взаимосвязанных модуля.

---

## 36.1. Модуль `Data`: JSON, CSV, TOML, INI, XML, YAML

Все форматы следуют единому соглашению имён (`parse_<fmt>`, `write_<fmt>`, `read_<fmt>`, `write_<fmt>_file`) плюс универсальные `pretty(fmt, val)` и `convert(val, target_fmt)`:

| Формат | Основные методы |
|---|---|
| **JSON** | `json_parse`/`parse_json`, `json_stringify`/`write_json`, `json_pretty`, `read_json`, `write_json_file`, `json_get(doc, path)`, `json_has`, `json_set` |
| **CSV** | `parse_csv`, `write_csv`, `read_csv`, `write_csv_file` |
| **TOML** | `parse_toml`, `write_toml`, `read_toml`, `write_toml_file` |
| **INI** | `parse_ini`, `write_ini`, `read_ini`, `write_ini_file` |
| **XML** | `parse_xml`, `write_xml`, `xml_query(doc, xpath_like)`, `read_xml`, `write_xml_file` |
| **YAML** | `parse_yaml`, `write_yaml`, `read_yaml`, `write_yaml_file` |
| Конвертация | `Data->>pretty(fmt, value)`, `Data->>convert(value, "json" \| "yaml" \| "toml" \| "ini" \| "csv" \| "xml")` |

```malgorath
#[lang(3.4)]
forge::entry ["DataFormatsDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> raw_json: string := "{\"app\": {\"name\": \"Malgorath\", \"ver\": \"3.4\"}, \"ok\": true}" ~cost(1);
    <mut> doc := Data->>json_parse(raw_json) ~cost(3);

    <imm> ver: string := Data->>json_get(doc, "app.ver") ~cost(2);
    doc := Data->>json_set(doc, "app.build", 340); ~cost(2)

    System->>out("Версия из JSON: {ver}"); ~cost(2)
    System->>out("Как TOML:\n{Data->>convert(doc, \"toml\")}"); ~cost(3)
    System->>out("Как YAML:\n{Data->>convert(doc, \"yaml\")}"); ~cost(3)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 36.2. Сжатие потоков (`Compress`) и архивы (`Archive`)

Модуль **`Compress`** работает с буферами и отдельными ZIP:
- `Compress->>gzip_compress(data)` / `gzip_decompress(gz_bytes)`
- `Compress->>zlib_compress(data)` / `zlib_decompress(z_bytes)`
- `Compress->>zip_create(zip_path, entries)` / `zip_list(zip_path)` / `zip_read(zip_path, entry_name)`

Модуль **`Archive`** предназначен для пакетной архивации каталогов и проверки целостности:
- `Archive->>zip_create(zip_path, src_paths)`
- `Archive->>zip_list(zip_path)` / `list(zip_path)`
- `Archive->>zip_extract(zip_path, dest_dir)` / `extract(...)` / `extract_one(zip_path, entry, dest)`
- `Archive->>verify(zip_path)` — проверяет архив без полной распаковки
- `Archive->>tar_create(tar_path, src_paths)` / `targz_create(tgz_path, src_paths)`
- `Archive->>gz_compress(bytes)` / `gz_decompress(bytes)`

```malgorath
#[lang(3.4)]
forge::entry ["CompressArchiveDemo"];
vault<Files@1.0>::bind;
#[clearance(user)]
#[budget(15000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> text := Text->>repeat("Malgorath-3.4 ", 20) ~cost(2);
    <imm> raw := Bytes->>from_string(text) ~cost(2);
    <imm> gz := Compress->>gzip_compress(raw) ~cost(5);
    <imm> back := Compress->>gzip_decompress(gz) ~cost(5);

    System->>out("До сжатия: {raw->>len()} байт, после gzip: {gz->>len()} байт"); ~cost(2)
    System->>out("Совпадает после распаковки? {back->>to_string() == text}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Попытка прочитать TOML функцией для JSON
<imm> cfg := Data->>json_parse("[package]\nname = \"app\"") ~cost(3);
```

**Стало (верно):**
```malgorath
<imm> cfg := Data->>parse_toml("[package]\nname = \"app\"") ~cost(3);
System->>out("Имя пакета: {cfg[\"package\"][\"name\"]}"); ~cost(2)
```

---

## Задания

1. Распарсите строку CSV с тремя столбцами (`name,role,score`) с помощью `Data->>parse_csv`, увеличьте всем `score` на 10 и преобразуйте таблицу в красивый JSON через `Data->>convert(..., "json")`.
2. Считайте `mlg.toml` через `Data->>read_toml` и выведите поля `[package]` в консоль.
3. Создайте архив `backup.zip` с помощью `Archive->>zip_create`, проверьте его целостность через `Archive->>verify` и выведите список файлов (`Archive->>zip_list`).
