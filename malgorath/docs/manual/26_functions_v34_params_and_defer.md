# Глава 26. Параметры v3.4: значения по умолчанию, именованные аргументы, ...T и defer

**Зачем это нужно:** в реальных проектах функции часто имеют необязательные настройки, переменное число аргументов и открывают ресурсы (файлы, сокеты, буферы), которые нужно гарантированно закрыть при любом выходе. В Malgorath 3.4 эти задачи решают параметры по умолчанию (`:=`), именованные аргументы (`name: value`), вариадики (`...args: T`) и отложенное выполнение `defer`.

---

## 26.1. Параметры со значением по умолчанию

Параметры по умолчанию указываются через `:=` после типа параметра. Они должны идти **после** обязательных параметров:

```malgorath
#[lang(3.4)]
forge::entry ["DefaultsDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(5000)]

seal [purity: io, depth: 8] log_msg(
    in text: string,
    in level: string := "INFO",
    in repeats: int := 1
): void
<{
    <mut> i: int := 0 ~cost(1);
    loopforge#counted(i < repeats; i := i + 1)
    <{
        System->>out("[{level}] {text}"); ~cost(2)
    }> ::end[loopforge];
}> ::end[log_msg];

seal [purity: io, depth: 8] main(): int
<{
    log_msg("Сервис запущен"); ~cost(5)
    log_msg("Высокая нагрузка", "WARN"); ~cost(5)
    log_msg("Тревога", "ERROR", 2); ~cost(10)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 26.2. Именованные аргументы (`name: value`)

Когда у функции много параметров, позиционный вызов легко перепутать. Именованные аргументы позволяют передавать параметры по имени через двоеточие `:`, в любом порядке:

```malgorath
#[lang(3.4)]
forge::entry ["NamedArgsDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(5000)]

seal [purity: io, depth: 8] connect_server(
    in host: string,
    in port: int := 8080,
    in tls: bool := true,
    in timeout_ms: int := 3000
): void
<{
    <imm> proto: string := branch (tls: "https") otherwise ("http") ~cost(2);
    System->>out("Подключение к {proto}://{host}:{port} (таймаут {timeout_ms} мс)"); ~cost(2)
}> ::end[connect_server];

seal [purity: io, depth: 8] main(): int
<{
    // Пропускаем port и tls, задаём только timeout_ms
    connect_server(host: "api.local", timeout_ms: 5000); ~cost(5)
    // Произвольный порядок именованных аргументов
    connect_server(tls: false, port: 9000, host: "localhost"); ~cost(5)
    return 0; ~cost(1)
}> ::end[main];
```

> **Правило смешивания:** позиционные аргументы всегда ставятся **до** именованных. После первого `имя: значение` все остальные аргументы тоже должны быть именованными.

---

## 26.3. Вариадические функции (`...args: T` и `args: ...T`)

Последний параметр функции может принимать произвольное количество аргументов одного типа и внутри тела доступен как массив `array<T>`:

```malgorath
#[lang(3.4)]
forge::entry ["VariadicDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(5000)]

seal [purity: pure, depth: 8] sum_all(in prefix: int, in ...nums: int): int
<{
    <mut> total: int := prefix ~cost(1);
    loopforge#each(x in nums)
    <{
        total := total + x; ~cost(1)
    }> ::end[loopforge];
    return total; ~cost(1)
}> ::end[sum_all];

seal [purity: io, depth: 8] main(): int
<{
    <imm> a: int := sum_all(100); ~cost(5)
    <imm> b: int := sum_all(100, 1, 2, 3, 4); ~cost(10)
    System->>out("a = {a}, b = {b}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

Обе формы записи эквивалентны: `in ...nums: int` и `in nums: ...int`.

---

## 26.4. Отложенное выполнение `defer` (LIFO)

Инструкция `defer` регистрирует действие (один оператор или блок `<{ ... }>`), которое **гарантированно выполнится при выходе из текущей функции**: при нормальном `return`, в конце тела или при перехваченном сбое `raise_fault`.

Если зарегистрировано несколько `defer`, они выполняются в **обратном порядке (LIFO — последний пришёл, первым ушёл)**:

```malgorath
#[lang(3.4)]
forge::entry ["DeferLifo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(5000)]

seal [purity: io, depth: 8] process_task(in fail_early: bool): int
<{
    System->>out("1. Открытие транзакции"); ~cost(2)
    defer System->>out("4. Закрытие транзакции (первый defer)");

    System->>out("2. Блокировка ресурса"); ~cost(2)
    defer <{
        System->>out("3. Снятие блокировки (второй defer)"); ~cost(2)
    }>;

    branch (fail_early:
        System->>out("Досрочный выход из-за условия!"); ~cost(2)
        return 1; ~cost(1)
    );

    System->>out("Обычная работа завершена"); ~cost(2)
    return 0; ~cost(1)
}> ::end[process_task];

seal [purity: io, depth: 8] main(): int
<{
    <imm> rc: int := process_task(true); ~cost(15)
    System->>out("Код возврата: {rc}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

Вывод:
```
1. Открытие транзакции
2. Блокировка ресурса
Досрочный выход из-за условия!
3. Снятие блокировки (второй defer)
4. Закрытие транзакции (первый defer)
Код возврата: 1
```

Это идеальный способ закрывать дескрипторы `File->>close(h)`, `Db->>close(db)`, освобождать `Mem->>free(ptr)` или откатывать временные файлы.

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Неверный знак присваивания для default-параметра и именованного аргумента
seal [purity: pure, depth: 4] scale(in x: int = 1): int <{ return x * 2; }> ::end[scale];
// scale(x := 5); // ошибка!
```

**Стало (верно):**
```malgorath
// В объявлении параметра используется ':=', а в именованном вызове ':'
seal [purity: pure, depth: 4] scale(in x: int := 1): int
<{
    return x * 2; ~cost(2)
}> ::end[scale];

// Вызов:
// <imm> res: int := scale(x: 5);
```

---

## Задания

1. Напишите функцию `format_tag(in text: string, in left: string := "[", in right: string := "]"): string`, которая оборачивает строку в указанные скобки, и вызовите её тремя способами: только с обязательным аргументом, с позиционными аргументами и с именованными аргументами (`right: ">>", text: "OK", left: "<<"`).
2. Создайте вариадическую функцию `max_of(in first: int, in ...rest: int): int`, возвращающую максимум из всех переданных чисел.
3. Напишите функцию `trace_stages()`, которая регистрирует три `defer`-сообщения (`"очистка A"`, `"очистка B"`, `"очистка C"`) и выходит по условию в середине функции. Проверьте порядок вывода.
