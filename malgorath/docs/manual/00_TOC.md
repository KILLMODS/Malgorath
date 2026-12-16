# Самоучитель Malgorath v3.4 (Полный курс: 54 главы)

Эта книга ведёт от самого первого запуска «Привет, мир!» до системного программирования, криптографии, баз данных, сети, многопоточности и создания собственных инструментов.

---

## Раздел I. Основы языка (Главы 1–17)

1. [Установка и первая программа](01_install_and_first_program.md)
2. [Что обязательно, что нет](02_syntax_required_vs_optional.md)
3. [Переменные и типы данных](03_variables_and_types.md)
4. [Ввод и вывод в консоли](04_input_and_output.md)
5. [Условия и выбор](05_conditions.md)
6. [Циклы и повторения](06_loops.md)
7. [Функции и правило вызова](07_functions_seal.md)
8. [Списки и словари](08_arrays_and_maps.md)
9. [Классы rune и точка](09_classes_rune_and_dot.md)
10. [Ошибки и их обработка](10_errors_forge_try.md)
11. [Работа с файлами](11_files.md)
12. [Математика и геометрия](12_math_algebra_geometry.md)
13. [Время, система Win и OS](13_time_win_os.md)
14. [Запуск в IDE и сборка в EXE](14_ide_and_exe.md)
15. [Учебные проекты 1–5](15_projects_01_to_05.md)
16. [Учебные проекты 6–10](16_projects_06_to_10.md)
17. [Каталог ошибок, шпаргалка и ответы (главы 1–16)](17_errors_cheatsheet_glossary.md)

## Раздел II. Расширенная система типов и синтаксис v3.4 (Главы 18–28)

18. [Целые числа фиксированной ширины и побитовые операции](18_bitwise_and_numeric_types.md)
19. [Структуры `struct` и раскладка памяти (`#[c_layout]`)](19_structs_and_memory_layout.md)
20. [Перечисления `enum` и расширенный `match`](20_enums_and_pattern_matching.md)
21. [Кортежи, диапазоны и итераторы (`Iter`)](21_tuples_ranges_and_iterators.md)
22. [Интерполяция и форматирование строк](22_string_interpolation_and_formatting.md)
23. [Лямбды, замыкания, ФВП и конвейер `|>`](23_lambdas_closures_and_hof.md)
24. [Интерфейсы `trait`, блоки `impl` и полиморфизм `dyn`](24_traits_impl_and_polymorphism.md)
25. [Обобщённое программирование (дженерики `<T>`) и `where`](25_generics_and_constraints.md)
26. [Параметры по умолчанию, именованные аргументы, `...T` и `defer`](26_functions_v34_params_and_defer.md)
27. [Метки циклов (`label`) и арены памяти (`arena_forge`)](27_loops_labels_and_arenas.md)
28. [Модули (`include`, `namespace`, `use`) и пакеты (`mlg.toml`)](28_modules_namespaces_and_packages.md)

## Раздел III. Коллекции, низкий уровень и бинарный анализ (Главы 29–34)

29. [Специализированные коллекции: `Set`, `Stack`, `Queue`, `Deque`, `Heap`, `SortedMap`, `LinkedList`, `Bitset`](29_collections_set_stack_queue.md)
30. [Низкоуровневая память: блоки `unsafe` и модуль `Mem`](30_unsafe_and_manual_memory.md)
31. [Динамические библиотеки FFI и обратные вызовы (`callbacks`)](31_ffi_and_callbacks.md)
32. [Потоковый бинарный ввод-вывод, `Bytes` и `mmap`](32_mmap_and_binary_streams.md)
33. [Анализ бинарных форматов (`Format`) и дизассемблирование (`Disasm`)](33_binary_formats_and_disasm.md)
34. [Сравнение (`Diff`) и проверяемые патчи `.mlgpatch` (`Patch`)](34_diff_and_binary_patches.md)

## Раздел IV. Стандартные модули: данные, БД, сеть и многопоточность (Главы 35–42)

35. [Продвинутый текст, кодировки (`Text`) и регулярные выражения (`Regex`)](35_text_encodings_and_regex.md)
36. [Форматы данных (`Data`) и архивация (`Compress`, `Archive`)](36_data_formats_and_archives.md)
37. [Хеширование (`Hash`) и детерминированный `Random`](37_hashing_and_random.md)
38. [Криптография и защита секретов (`Crypto`)](38_cryptography_and_secrets.md)
39. [Встроенная база данных SQLite (`Db`), транзакции и миграции](39_sqlite_database_and_migrations.md)
40. [Длинная арифметика (`BigNum`), математический анализ (`Calculus`) и БПФ (`Complex`)](40_bignum_calculus_and_complex.md)
41. [Сеть: HTTP, TCP/UDP, WebSocket и SSE (`Net`)](41_network_http_tcp_ws.md)
42. [Многопоточность (`Thread`), задачи, каналы и мьютексы](42_threads_tasks_and_channels.md)

## Раздел V. Система, графика, инструменты CLI и IDE (Главы 43–49)

43. [Процессы (`Process`), переменные окружения (`Env`) и CLI-аргументы (`Args`)](43_process_env_and_args.md)
44. [Консольный интерфейс (`Console`) и структурное логирование (`Log`)](44_console_tui_and_logging.md)
45. [Системный аудит (`SystemCore`) и автоматизация устройств (`Control` и ADB)](45_systemcore_and_control_automation.md)
46. [Графика (`Image`), окна (`Gui`), звук (`Audio`) и черепашья графика/графики (`Arrow`)](46_graphics_gui_audio_and_arrow.md)
47. [CLI, REPL, форматер (`fmt`), профилирование и нативная компиляция](47_cli_repl_fmt_and_native_jit.md)
48. [Тестирование (`#[test]`, `Test`), фаззинг и документация `///` (`doc`)](48_testing_fuzzing_and_docgen.md)
49. [Интеграция с IDE (`malgorath-lsp`), отладка (`DAP`) и умная диагностика](49_lsp_dap_and_diagnostics.md)

## Раздел VI. Практикум v3.4 и итоговый справочник (Главы 50–54)

50. [Проект 11: Локальный HTTP API-сервис заметок на SQLite + JSON + Log](50_project11_http_api_and_sqlite.md)
51. [Проект 12: Многопоточный аудитор целостности файлов (`Thread` + `Hash` + `Console`)](51_project12_parallel_hash_auditor.md)
52. [Проект 13: Инспектор бинарников, дизассемблер и менеджер патчей](52_project13_binary_inspector_disasm.md)
53. [Проект 14: Шифрованный менеджер секретов (`Crypto` + `Db` + `Console`/`Gui`)](53_project14_crypto_vault_and_gui.md)
54. [Полная шпаргалка Malgorath v3.4, карта библиотек, ошибки E001–E043 и ответы (главы 18–49)](54_v34_reference_cheatsheet_and_answers.md)

---

## Как работать с книгой

1. Откройте нужную главу и разберите короткий пример.
2. Перепишите код в файл `.mlg`, проверьте типы (`malgo-raf --check файл.mlg`) и запустите.
3. Решите 3 задания в конце главы и сверьтесь с разделом ответов в **Главе 17** (для глав 1–16) или **Главе 54** (для глав 18–49).

Готовые учебные исходники также лежат в папке `examples/`.

