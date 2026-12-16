# Самоучитель по Malgorath v3.4

Этот учебник последовательно знакомит с языком **Malgorath v3.4**: от самых первых шагов в консоли до системного программирования, криптографии, баз данных, сети, многопоточности и создания собственных инструментов. Книга состоит из **54 глав** с примерами, типичными ошибками и заданиями с ответами.

Откройте подробное оглавление: [docs/manual/00_TOC.md](manual/00_TOC.md)

## Быстрый старт

1. Установите язык: на Windows запустите `install.bat` в корне проекта, на Linux/macOS — `./install.sh`.
2. Проверьте установку: `malgo-raf --doctor`.
3. Создайте `hello.mlg`:

```malgorath
#[lang(3.4)]
forge::entry["hello"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(30)]

seal [purity: io, depth: 4] main(): int
<{
    <imm> ver: string := "3.4" ~cost(1);
    System->>out("Привет, Malgorath v{ver}!"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

4. Запустите программу:

```bash
malgo-raf hello.mlg
```

## Главное правило о функциях

> **Объявить функцию мало, её нужно вызвать.**
> Объявление `seal` или метода класса само по себе не выполняется.
> Код внутри сработает только после явного вызова, например `say();`.

## Содержание по главам

### Раздел I. Основы языка (1–17)
- [Глава 1. Установка и первая программа](manual/01_install_and_first_program.md)
- [Глава 2. Что обязательно, что нет](manual/02_syntax_required_vs_optional.md)
- [Глава 3. Переменные и типы данных](manual/03_variables_and_types.md)
- [Глава 4. Ввод и вывод в консоли](manual/04_input_and_output.md)
- [Глава 5. Условия и выбор](manual/05_conditions.md)
- [Глава 6. Циклы и повторения](manual/06_loops.md)
- [Глава 7. Функции и правило вызова](manual/07_functions_seal.md)
- [Глава 8. Списки и словари](manual/08_arrays_and_maps.md)
- [Глава 9. Классы rune и точка](manual/09_classes_rune_and_dot.md)
- [Глава 10. Ошибки и их обработка](manual/10_errors_forge_try.md)
- [Глава 11. Работа с файлами](manual/11_files.md)
- [Глава 12. Математика и геометрия](manual/12_math_algebra_geometry.md)
- [Глава 13. Время, система Win и OS](manual/13_time_win_os.md)
- [Глава 14. Запуск в IDE и сборка в EXE](manual/14_ide_and_exe.md)
- [Глава 15. Учебные проекты 1–5](manual/15_projects_01_to_05.md)
- [Глава 16. Учебные проекты 6–10](manual/16_projects_06_to_10.md)
- [Глава 17. Каталог ошибок, шпаргалка и ответы (главы 1–16)](manual/17_errors_cheatsheet_glossary.md)

### Раздел II. Расширенная система типов и синтаксис v3.4 (18–28)
- [Глава 18. Целые числа фиксированной ширины и побитовые операции](manual/18_bitwise_and_numeric_types.md)
- [Глава 19. Структуры `struct` и раскладка памяти (`#[c_layout]`)](manual/19_structs_and_memory_layout.md)
- [Глава 20. Перечисления `enum` и расширенный `match`](manual/20_enums_and_pattern_matching.md)
- [Глава 21. Кортежи, диапазоны и итераторы (`Iter`)](manual/21_tuples_ranges_and_iterators.md)
- [Глава 22. Интерполяция и форматирование строк](manual/22_string_interpolation_and_formatting.md)
- [Глава 23. Лямбды, замыкания, ФВП и конвейер `|>`](manual/23_lambdas_closures_and_hof.md)
- [Глава 24. Интерфейсы `trait`, блоки `impl` и полиморфизм `dyn`](manual/24_traits_impl_and_polymorphism.md)
- [Глава 25. Обобщённое программирование (дженерики `<T>`) и `where`](manual/25_generics_and_constraints.md)
- [Глава 26. Параметры по умолчанию, именованные аргументы, `...T` и `defer`](manual/26_functions_v34_params_and_defer.md)
- [Глава 27. Метки циклов (`label`) и арены памяти (`arena_forge`)](manual/27_loops_labels_and_arenas.md)
- [Глава 28. Модули (`include`, `namespace`, `use`) и пакеты (`mlg.toml`)](manual/28_modules_namespaces_and_packages.md)

### Раздел III. Коллекции, низкий уровень и бинарный анализ (29–34)
- [Глава 29. Специализированные коллекции: `Set`, `Stack`, `Queue`, `Deque`, `Heap`, `SortedMap`, `LinkedList`, `Bitset`](manual/29_collections_set_stack_queue.md)
- [Глава 30. Низкоуровневая память: блоки `unsafe` и модуль `Mem`](manual/30_unsafe_and_manual_memory.md)
- [Глава 31. Динамические библиотеки FFI и обратные вызовы (`callbacks`)](manual/31_ffi_and_callbacks.md)
- [Глава 32. Потоковый бинарный ввод-вывод, `Bytes` и `mmap`](manual/32_mmap_and_binary_streams.md)
- [Глава 33. Анализ бинарных форматов (`Format`) и дизассемблирование (`Disasm`)](manual/33_binary_formats_and_disasm.md)
- [Глава 34. Сравнение (`Diff`) и проверяемые патчи `.mlgpatch` (`Patch`)](manual/34_diff_and_binary_patches.md)

### Раздел IV. Стандартные модули: данные, БД, сеть и многопоточность (35–42)
- [Глава 35. Продвинутый текст, кодировки (`Text`) и регулярные выражения (`Regex`)](manual/35_text_encodings_and_regex.md)
- [Глава 36. Форматы данных (`Data`) и архивация (`Compress`, `Archive`)](manual/36_data_formats_and_archives.md)
- [Глава 37. Хеширование (`Hash`) и детерминированный `Random`](manual/37_hashing_and_random.md)
- [Глава 38. Криптография и защита секретов (`Crypto`)](manual/38_cryptography_and_secrets.md)
- [Глава 39. Встроенная база данных SQLite (`Db`), транзакции и миграции](manual/39_sqlite_database_and_migrations.md)
- [Глава 40. Длинная арифметика (`BigNum`), математический анализ (`Calculus`) и БПФ (`Complex`)](manual/40_bignum_calculus_and_complex.md)
- [Глава 41. Сеть: HTTP, TCP/UDP, WebSocket и SSE (`Net`)](manual/41_network_http_tcp_ws.md)
- [Глава 42. Многопоточность (`Thread`), задачи, каналы и мьютексы](manual/42_threads_tasks_and_channels.md)

### Раздел V. Система, графика, инструменты CLI и IDE (43–49)
- [Глава 43. Процессы (`Process`), переменные окружения (`Env`) и CLI-аргументы (`Args`)](manual/43_process_env_and_args.md)
- [Глава 44. Консольный интерфейс (`Console`) и структурное логирование (`Log`)](manual/44_console_tui_and_logging.md)
- [Глава 45. Системный аудит (`SystemCore`) и автоматизация устройств (`Control` и ADB)](manual/45_systemcore_and_control_automation.md)
- [Глава 46. Графика (`Image`), окна (`Gui`), звук (`Audio`) и черепашья графика/графики (`Arrow`)](manual/46_graphics_gui_audio_and_arrow.md)
- [Глава 47. CLI, REPL, форматер (`fmt`), профилирование и нативная компиляция](manual/47_cli_repl_fmt_and_native_jit.md)
- [Глава 48. Тестирование (`#[test]`, `Test`), фаззинг и документация `///` (`doc`)](manual/48_testing_fuzzing_and_docgen.md)
- [Глава 49. Интеграция с IDE (`malgorath-lsp`), отладка (`DAP`) и умная диагностика](manual/49_lsp_dap_and_diagnostics.md)

### Раздел VI. Практикум v3.4 и итоговый справочник (50–54)
- [Глава 50. Проект 11: Локальный HTTP API-сервис заметок на SQLite + JSON + Log](manual/50_project11_http_api_and_sqlite.md)
- [Глава 51. Проект 12: Многопоточный аудитор целостности файлов (`Thread` + `Hash` + `Console`)](manual/51_project12_parallel_hash_auditor.md)
- [Глава 52. Проект 13: Инспектор бинарников, дизассемблер и менеджер патчей](manual/52_project13_binary_inspector_disasm.md)
- [Глава 53. Проект 14: Шифрованный менеджер секретов (`Crypto` + `Db` + `Console`/`Gui`)](manual/53_project14_crypto_vault_and_gui.md)
- [Глава 54. Полная шпаргалка Malgorath v3.4, карта библиотек, ошибки E001–E043 и ответы](manual/54_v34_reference_cheatsheet_and_answers.md)
