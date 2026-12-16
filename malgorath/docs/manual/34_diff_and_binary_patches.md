# Глава 34. Сравнение (`Diff`) и проверяемые патчи `.mlgpatch` (`Patch`)

**Зачем это нужно:** обновления приложений, локализация ресурсов и диагностика конфигов требуют точного сравнения версий (текстовых и бинарных) и безопасного наката исправлений. Модули **`Diff`** и **`Patch`** в Malgorath 3.4 выполняют построчное LCS-сравнение, побайтовый diff и создают криптографически проверяемые патчи формата **`.mlgpatch`**.

---

## 34.1. Текстовое и байтовое сравнение (`Diff`)

| Метод | Назначение |
|---|---|
| `Diff->>text(old_str, new_str)` | Возвращает массив изменений (`op`: `" "`, `"-"`, `"+"`; `text`) по алгоритму LCS |
| `Diff->>files(path_a, path_b)` | Читает два текстовых файла и строит построчный diff |
| `Diff->>bytes(bytes_a, bytes_b)` | Побайтовое сравнение двух буферов `bytes` |
| `Diff->>format_console(diff_array [, color])` | Красиво форматирует diff для вывода в терминал (с ANSI-цветом по умолчанию) |

```malgorath
#[lang(3.4)]
forge::entry ["DiffDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(5000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> v1: string := "port = 8080\nmode = dev\nlog = false" ~cost(1);
    <imm> v2: string := "port = 8443\nmode = prod\ntls = true\nlog = false" ~cost(1);

    <imm> changes := Diff->>text(v1, v2) ~cost(5);
    <imm> view: string := Diff->>format_console(changes, false) ~cost(3);
    System->>out(view); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 34.2. Бинарные патчи `.mlgpatch` (`Patch`)

Формат `.mlgpatch` сохраняет:
- `source_sha256` — контрольную сумму исходного файла;
- `target_sha256` — контрольную сумму ожидаемого результата;
- `target_size` и список изменённых блоков (`hunks`).

При вызове **`Patch->>apply(target_file, patch_file)`**:
1. Проверяется `source_sha256` целевого файла — если файл уже другой версии или повреждён, патч откажется применяться.
2. Автоматически создаётся резервная копия `<target_file>.bak`.
3. Накатываются изменения и повторно сверяется `target_sha256`.
4. При необходимости всё мгновенно откатывается вызовом **`Patch->>revert(target_file)`** из `.bak`.

```malgorath
#[lang(3.4)]
forge::entry ["PatchRoundtrip"];
vault<Files@1.0>::bind;
#[clearance(user)]
#[budget(15000)]

seal [purity: io, depth: 8] main(): int
<{
    // Подготовим старый и новый бинарные файлы
    <imm> f1 := File->>open("app_v1.bin", "w") ~cost(2);
    File->>write_bytes(f1, Bytes->>from_string("CORE_VERSION_001")); ~cost(2)
    File->>close(f1); ~cost(2)

    <imm> f2 := File->>open("app_v2.bin", "w") ~cost(2);
    File->>write_bytes(f2, Bytes->>from_string("CORE_VERSION_304")); ~cost(2)
    File->>close(f2); ~cost(2)

    // Создадим файл патча
    <imm> hunks: int := Patch->>create("app_v1.bin", "app_v2.bin", "upgrade.mlgpatch") ~cost(5);
    System->>out("Создан upgrade.mlgpatch (изменённых блоков: {hunks})"); ~cost(2)

    // Применим патч к app_v1.bin
    <imm> backup_path: string := Patch->>apply("app_v1.bin", "upgrade.mlgpatch") ~cost(5);
    System->>out("Патч применён, бэкап: {backup_path}"); ~cost(2)
    System->>out("Содержимое app_v1.bin после патча: {File->>read_all_text(\"app_v1.bin\")}"); ~cost(3)

    // Откат обратно к версии 1
    Patch->>revert("app_v1.bin"); ~cost(5)
    System->>out("После revert: {File->>read_all_text(\"app_v1.bin\")}"); ~cost(3)
    return 0; ~cost(1)
}> ::end[main];
```

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Повторное применение патча к файлу, который уже обновлён
Patch->>apply("app_v1.bin", "upgrade.mlgpatch"); // OK первый раз
Patch->>apply("app_v1.bin", "upgrade.mlgpatch"); // Ошибка: source_sha256 больше не совпадает!
```

**Стало (верно):**
```malgorath
forge_try
<{
    Patch->>apply("app_v1.bin", "upgrade.mlgpatch"); ~cost(5)
}>
forge_catch (err)
<{
    System->>out("Патч неприменим: {err}"); ~cost(2)
}> ::end[forge_try];
```

---

## Задания

1. Сравните два конфигурационных текста через `Diff->>text` и посчитайте отдельно количество добавленных (`op == "+"`) и удалённых (`op == "-"`) строк.
2. Создайте два файла `old.dat` и `new.dat`, сгенерируйте между ними `delta.mlgpatch`, примените его к копии `old.dat` и проверьте совпадение содержимого с `new.dat`.
3. Выполните `Patch->>revert` на обновлённом файле и убедитесь, что он вернулся к исходному состоянию.
