# Глава 52. Проект 13: Инспектор бинарников, дизассемблер и менеджер патчей

**Зачем это нужно:** при анализе скомпилированных программ, ресурсов и обновлений полезно иметь единый инструмент, который умеет:
1. определять формат файла (`Format`),
2. быстро сканировать его сигнатуры без загрузки в ОЗУ целиком (`File->>mmap_*`),
3. извлекать строки и дизассемблировать секцию кода (`Disasm`),
4. создавать и откатывать бинарные патчи `.mlgpatch` (`Patch`).

---

## 52.1. Полный код инспектора (`project13_bin_inspector.mlg`)

```malgorath
#[lang(3.4)]
forge::entry ["BinaryInspectorTool"];
vault<Files@1.0, Time@1.0>::bind;
#[clearance(user)]
#[budget(150000)]

seal [purity: io, depth: 8] inspect_binary(in path: string): void
<{
    Console->>set_color("yellow"); ~cost(1)
    System->>out("=== Инспекция файла: {path} ==="); ~cost(2)
    Console->>reset(); ~cost(1)

    <imm> kind: string := Format->>detect(path) ~cost(3);
    System->>out("Сигнатурный формат: {kind}"); ~cost(2)

    // Быстрое отображение в память для чтения заголовка и поиска подписи
    <imm> mm := File->>mmap_open(path) ~cost(5);
    defer File->>mmap_close(mm);

    <imm> fsize: int := File->>mmap_len(mm) ~cost(1);
    <imm> first4 := File->>mmap_read_bytes(mm, 0, branch (fsize >= 4: 4) otherwise (fsize)) ~cost(2);
    System->>out("Размер: {fsize} байт | Заголовок (hex): {first4->>to_hex()}"); ~cost(2)

    // Глубокий разбор структуры формата
    forge_try
    <{
        <imm> parsed := Format->>parse(path) ~cost(8);
        System->>out("Метаданные формата: {parsed}"); ~cost(2)
    }>
    forge_catch (err)
    <{
        System->>out("Подробный парсер недоступен для типа {kind}: {err}"); ~cost(2)
    }> ::end[forge_try];

    // Поиск печатных ASCII-строк длиной >= 6
    <imm> ascii_strs := Disasm->>find_strings(path, 6) ~cost(10);
    System->>out("Найдено ASCII-строк (>=6): {ascii_strs->>len()}"); ~cost(2)
    <mut> idx: int := 0 ~cost(1);
    loopforge#counted(idx < ascii_strs->>len() && idx < 5; idx := idx + 1)
    <{
        <imm> item := ascii_strs[idx] ~cost(1);
        System->>out("  +0x{item[\"offset\"]:06X}: \"{item[\"text\"]}\""); ~cost(2)
    }> ::end[loopforge];

    // Если это Windows PE — дизассемблируем первые 10 инструкций секции .text
    branch (kind == "PE":
        forge_try
        <{
            <imm> code := Disasm->>decode_pe_section(path, ".text", 10) ~cost(15);
            System->>out("Первые инструкции .text:"); ~cost(2)
            loopforge#each(ins in code)
            <{
                System->>out("  0x{ins[\"address\"]:08X}  {ins[\"text\"]}"); ~cost(2)
            }> ::end[loopforge];
        }>
        forge_catch (e)
        <{
            System->>out("Не удалось дизассемблировать .text: {e}"); ~cost(2)
        }> ::end[forge_try];
    );
}> ::end[inspect_binary];

seal [purity: io, depth: 8] demo_patch_workflow(): void
<{
    // Демонстрация безопасного создания и применения бинарного патча
    <imm> fa := File->>open("fw_v1.bin", "w") ~cost(2);
    File->>write_bytes(fa, Bytes->>from_array([0x4D, 0x4C, 0x47, 0x01, 0x00, 0x10])); ~cost(2)
    File->>close(fa); ~cost(2)

    <imm> fb := File->>open("fw_v2.bin", "w") ~cost(2);
    File->>write_bytes(fb, Bytes->>from_array([0x4D, 0x4C, 0x47, 0x03, 0x04, 0xFF])); ~cost(2)
    File->>close(fb); ~cost(2)

    <imm> hunks: int := Patch->>create("fw_v1.bin", "fw_v2.bin", "fw_update.mlgpatch") ~cost(5);
    <imm> bak: string := Patch->>apply("fw_v1.bin", "fw_update.mlgpatch") ~cost(5);
    System->>out("Патч применён ({hunks} hunk), резервная копия: {bak}"); ~cost(2)

    <imm> byte_diff := Diff->>bytes(
        Bytes->>from_array([0x4D, 0x4C, 0x47, 0x01]),
        Bytes->>from_array([0x4D, 0x4C, 0x47, 0x03])
    ) ~cost(3);
    System->>out("Отличий в заголовке: {byte_diff->>len()}"); ~cost(2)
}> ::end[demo_patch_workflow];

seal [purity: io, depth: 8] main(): int
<{
    demo_patch_workflow(); ~cost(30)
    inspect_binary("fw_v1.bin"); ~cost(40)
    return 0; ~cost(1)
}> ::end[main];
```

---

## Идеи для доработки

1. Подключите `Args` с подкомандами `inspect <file>`, `disasm <pe> <section>`, `patch-create <old> <new> <out>`, `patch-apply <target> <patch>` и `patch-revert <target>`.
2. Для ELF-файлов (`kind == "ELF"`) выведите таблицу секций и точку входа.
3. Посчитайте количество инструкций `call` и `ret` в секции `.text`, используя `Disasm->>find_calls`.
