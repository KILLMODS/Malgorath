# Глава 15. Учебные проекты 1-5

Зачем это нужно: закрепить основы языка на пяти законченных программах от простого к среднему.

## Проект 1. Калькулятор

Цель: безопасно считать `+`, `-`, `*`, `/` и не падать при делении на ноль.
Полный файл: `examples/14_proj01_calculator.mlg`.

```malgorath
#[lang(3.0)]
forge::entry["proj01_calc"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(60)]

seal[purity: pure, depth: 4]
calc(in op: string, in a: double, in b: double):
result<double, MathError> <{
    if (op == "/" && b == 0.0) <{
        seal_return Err("На ноль делить нельзя");
    }>
    match (op) <{
        "+" => <{ seal_return Ok(a + b); }>
        "/" => <{ seal_return Ok(a / b); }>
        _ => <{ seal_return Err("Неизвестный знак"); }>
    }>
}> ::end[calc];

open<imm> r: result<double, MathError> :=
    calc("/", 10.0, 0.0) ~cost(1) ~mem(stack);
if (r->>is_ok()) <{
    System->>echoln(r->>unwrap());
}> else <{
    System->>echoln(r->>err_message());
}>
```

Разбор по строкам:
- Строки 7-18: функция `calc` проверяет операцию и возвращает `Ok` или `Err`.
- Строки 20-21: вызываем `calc` и сохраняем результат.
- Строки 22-26: безопасно печатаем ответ или текст ошибки.

Типичная ошибка: забыть `if (b == 0.0)` и получить падение `MathError`.
Усложни сам: добавь чтение `op`, `a` и `b` от пользователя через `System->>input`.

## Проект 2. Угадай число

Цель: найти загаданное число от 1 до 100 методом деления пополам.
Полный файл: `examples/15_proj02_guess_number.mlg`.

```malgorath
#[lang(3.0)]
forge::entry["proj02_guess"];
vault<Program@1.0, System@1.0>::bind;
#[clearance(user)]
#[budget(80)]

open<imm> secret: int := 73 ~cost(1) ~mem(stack);
open<mut> lo: int := 1 ~cost(1) ~mem(stack);
open<mut> hi: int := 100 ~cost(1) ~mem(stack);

while (lo <= hi) <{
    open<imm> mid: int :=
        (lo + hi) / 2 ~cost(1) ~mem(stack);
    if (mid == secret) <{
        System->>echoln(
            System->>format("Найдено: {}", mid)
        );
        break;
    }> else if (mid < secret) <{
        lo := mid + 1;
    }> else <{
        hi := mid - 1;
    }>
}>
```

Разбор по строкам:
- Строки 7-9: храним цель и границы поиска.
- Строки 11-21: на каждом шаге проверяем середину `mid` и сдвигаем `lo` или `hi`.

Типичная ошибка: забыть `break;` после нахождения числа.
Усложни сам: замени `mid` на ввод игрока `System->>input_int("Ваш вариант: ", true)`.

## Проект 3. Подсчёт слов

Цель: прочитать текст из файла и посчитать количество строк и слов.
Полный файл: `examples/16_proj03_word_count.mlg`.

```malgorath
#[lang(3.0)]
forge::entry["proj03_words"];
vault<Program@1.0, System@1.0, Files@1.0>::bind;
#[clearance(user)]
#[budget(80)]

open<imm> f: string := "wc.txt" ~cost(1) ~mem(heap);
open<imm> hw: FileHandle :=
    File->>open(f, "write")->>unwrap() ~cost(1) ~mem(stack);
File->>write_text(hw, "один два\nтри")->>unwrap();
File->>close(hw)->>unwrap();

open<imm> txt: string :=
    File->>read_all_text(f)->>unwrap() ~cost(1) ~mem(heap);
open<imm> lines: array<string> :=
    txt->>trim()->>split("\n") ~cost(1) ~mem(heap);
System->>echoln(
    System->>format("Строк: {}", lines->>len())
);
File->>delete(f)->>unwrap();
```

Разбор по строкам:
- Строки 7-11: создаём текстовый файл, записываем две строки, закрываем его.
- Строки 13-17: читаем текст целиком, режем по `\n` и выводим длину списка.
- Строка 18: удаляем временный файл.

Типичная ошибка: считать пустые слова после двойного пробела без проверки `w->>len() > 0`.
Усложни сам: выведи самое частое слово из словаря `freq`.

## Проект 4. Проверка копии файла

Цель: скопировать двоичный файл и сверить контрольную сумму байтов.
Полный файл: `examples/17_proj04_verified_copy.mlg`.

```malgorath
#[lang(3.0)]
forge::entry["proj04_copy"];
vault<Program@1.0, System@1.0, Files@1.0>::bind;
#[clearance(user)]
#[budget(90)]

seal[purity: io, depth: 6]
csum(in path: string): result<int, IoError> <{
    open<imm> h: FileHandle :=
        File->>open(path, "read")? ~cost(1) ~mem(stack);
    open<imm> sz: int :=
        File->>size(h)? ~cost(1) ~mem(stack);
    open<imm> buf: bytes :=
        File->>read_bytes(h, sz)? ~cost(1) ~mem(heap);
    File->>close(h)?;
    open<mut> s: int := 0 ~cost(1) ~mem(stack);
    for (i: int := 0; i < buf->>len(); i := i + 1) <{
        s := s + cast<int>(buf->>get(i));
    }>
    seal_return Ok(s);
}> ::end[csum];

open<imm> h: FileHandle :=
    File->>open("a.bin", "write")->>unwrap()
    ~cost(1) ~mem(stack);
File->>write_bytes(h, Bytes->>from_array([1, 2, 3]))
    ->>unwrap();
File->>close(h)->>unwrap();
File->>copy("a.bin", "b.bin")->>unwrap();
prove(csum("a.bin")->>unwrap() == csum("b.bin")->>unwrap(),
      "Суммы не совпали");
System->>echoln("Копия подтверждена!");
File->>delete("a.bin")->>unwrap();
File->>delete("b.bin")->>unwrap();
```

Разбор по строкам:
- Строки 7-20: функция `csum` читает все байты и суммирует их.
- Строки 22-33: создаём файл, копируем его и проверяем равенство сумм через `prove`.

Типичная ошибка: забыть закрыть дескриптор записи перед `File->>copy`.
Усложни сам: проверь размер файла-копии через `File->>stat`.

## Проект 5. Hex-просмотрщик

Цель: читать двоичный файл кусками по 8 байт и печатать шестнадцатеричный код.
Полный файл: `examples/18_proj05_hex_viewer.mlg`.

```malgorath
#[lang(3.0)]
forge::entry["proj05_hex"];
vault<Program@1.0, System@1.0, Files@1.0>::bind;
#[clearance(user)]
#[budget(90)]

open<imm> h: FileHandle :=
    File->>open("h.bin", "write")->>unwrap()
    ~cost(1) ~mem(stack);
File->>write_bytes(h, Bytes->>from_string("Malgorath"))
    ->>unwrap();
File->>close(h)->>unwrap();

open<imm> r: FileHandle :=
    File->>open("h.bin", "read")->>unwrap()
    ~cost(1) ~mem(stack);
while (true) <{
    open<imm> chunk: bytes :=
        File->>read_bytes(r, 8)->>unwrap()
        ~cost(1) ~mem(heap);
    if (chunk->>len() == 0) <{ break; }>
    System->>echoln(chunk->>to_hex());
}>
File->>close(r)->>unwrap();
File->>delete("h.bin")->>unwrap();
```

Разбор по строкам:
- Строки 7-12: готовим файл со строкой байтов.
- Строки 17-23: цикл читает по 8 байт, пока длина куска не станет `0`.

Типичная ошибка: не проверять `chunk->>len() == 0`, получая вечный цикл.
Усложни сам: печатай смещение в байтах слева от каждой строки.
