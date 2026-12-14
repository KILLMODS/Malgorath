# Самоучитель по Malgorath v3.1

Этот учебник написан для новичков, которые впервые пробуют программировать.
Книга разбита на 18 коротких глав, которые удобно читать с телефона и с компьютера.

Откройте оглавление: [docs/manual/00_TOC.md](manual/00_TOC.md)

## Быстрый старт

1. Установите язык: на Windows запустите `install.bat` в корне проекта, на Linux/macOS `./install.sh`.
2. Проверьте установку: `malgo-raf --doctor`.
3. Создайте `hello.mlg`:

```malgorath
#[lang(3.0)]
forge::entry["hello"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(30)]

System->>echoln("Привет, Malgorath v3.1!");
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
- [Глава 15. Учебные проекты 1-5](manual/15_projects_01_to_05.md)
- [Глава 16. Учебные проекты 6-10](manual/16_projects_06_to_10.md)
- [Глава 17. Каталог ошибок, шпаргалка и ответы](manual/17_errors_cheatsheet_glossary.md)
