# Глава 11. Работа с файлами

Зачем это нужно: чтобы сохранять данные на диск и читать их обратно.

## Основы работы с файлами

Любая операционная система работает с файлом по общей схеме:
1. Открыть файл с нужным режимом и получить дескриптор (`FileHandle`).
2. Прочитать или записать текст или байты.
3. Переместить курсор (`seek`, `tell`) при необходимости.
4. Закрыть дескриптор (`File->>close(h)`).

Режимы `File->>open(путь, режим)`:
- `"read"` - только чтение;
- `"write"` - запись с перезаписью;
- `"append"` - дописать в конец;
- `"read_write"` - чтение и запись;
- `"create_new"` - создать только новый файл (иначе ошибка).

Также доступны `File->>open_with_flags`, кодировки `"utf8"`, `"ascii"`, `"utf16"`,
`File->>stat(путь)`, блокировка `File->>lock`, ссылки, обход папок `walk_dir`,
поиск байтов `find_bytes`, правка `patch_bytes` (создаёт `.bak`) и разбор
заголовков `read_header` (PE, ELF, ZIP, PNG).

Если забыть закрыть файл, VM закроет его сама и выведет предупреждение `W001`.

## Пример кода

```malgorath
#[lang(3.0)]
forge::entry["files_demo"];
vault<Program@1.0, System@1.0, Files@1.0>::bind;
#[clearance(user)]
#[budget(80)]

open<imm> p: string := "demo.txt" ~cost(1) ~mem(heap);
open<imm> hw: FileHandle :=
    File->>open(p, "write")->>unwrap() ~cost(1) ~mem(stack);
File->>write_text(hw, "Привет, файл!")->>unwrap();
File->>close(hw)->>unwrap();

open<imm> txt: string :=
    File->>read_all_text(p)->>unwrap() ~cost(1) ~mem(heap);
System->>echoln("Прочитано: " + txt);
File->>delete(p)->>unwrap();
```

## Что выведет программа

```text
Прочитано: Привет, файл!
```

## Типичная ошибка

Забыть `Files@1.0` в строке `vault<...>::bind;` или не закрыть файл.

Было (ошибка):

```malgorath
vault<Program@1.0, System@1.0>::bind;
open<imm> s: string := File->>read_all_text("a.txt")?
```

Стало (верно):

```malgorath
vault<Program@1.0, System@1.0, Files@1.0>::bind;
open<imm> s: string :=
    File->>read_all_text("a.txt")->>unwrap_or("")
    ~cost(1) ~mem(heap);
```

## Задания

1. Запишите в файл 3 строки и прочитайте их списком через `File->>read_lines`.
2. Узнайте размер файла с помощью `File->>stat(p)`.
3. Соедините имя папки и файла безопасной функцией `Path->>join("logs", "app.txt")`.
