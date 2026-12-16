# Глава 42. Многопоточность (`Thread`), задачи, каналы и мьютексы

**Зачем это нужно:** современные процессоры имеют десятки ядер, а сетевые и дисковые операции не должны замораживать программу. Модуль **`Thread`** в Malgorath 3.4 позволяет запускать настоящие системные потоки (`spawn`), асинхронные задачи (`async_spawn`), параллельную обработку массивов (`parallel_map`), безопасные каналы (`channel`) и мьютексы (`mutex_new`).

---

## 42.1. Потоки (`spawn`), задачи (`async_spawn`) и `parallel_map`

Для запуска фоновых вычислений VM клонирует скомпилированный модуль и изолирует передаваемые значения — гонки данных по случайным общим переменным исключены на уровне модели передачи сообщений.

| Метод | Описание |
|---|---|
| `Thread->>spawn(fn, ...args)` | Запускает `seal`-функцию или замыкание в отдельном ОС-потоке, возвращает `ThreadHandle` |
| `Thread->>async_spawn(fn, ...args)` | Запускает задачу, возвращает `TaskHandle` |
| `Thread->>parallel_map(arr, fn)` | Параллельно применяет функцию к элементам массива на нескольких ядрах |
| `handle->>join()` / `handle->>await()` | Ожидает завершения потока/задачи и возвращает результат |
| `handle->>is_finished()` | Неблокирующая проверка завершения |
| `Thread->>sleep_ms(ms)` / `sleep(sec)` | Пауза текущего потока |
| `Thread->>yield_now()` | Передача кванта времени планировщику ОС |
| `Thread->>available_parallelism()` / `cpu_count()` | Число доступных логических ядер CPU |

```malgorath
#[lang(3.4)]
forge::entry ["ThreadsDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(20000)]

seal [purity: pure, depth: 8] heavy_square(in n: int): int
<{
    <mut> acc: int := 0 ~cost(1);
    <mut> i: int := 1 ~cost(1);
    loopforge#counted(i <= n; i := i + 1)
    <{
        acc := acc + i; ~cost(1)
    }> ::end[loopforge];
    return acc; ~cost(1)
}> ::end[heavy_square];

seal [purity: io, depth: 8] main(): int
<{
    System->>out("Доступно ядер CPU: {Thread->>available_parallelism()}"); ~cost(2)

    <imm> t1 := Thread->>spawn(heavy_square, 1000) ~cost(5);
    <imm> t2 := Thread->>async_spawn(heavy_square, 2000) ~cost(5);

    <imm> r1: int := t1->>join() ~cost(2);
    <imm> r2: int := t2->>await() ~cost(2);
    System->>out("t1={r1}, t2={r2}"); ~cost(2)

    <imm> batch := Thread->>parallel_map([10, 20, 30, 40], (x: int) => x * x) ~cost(10);
    System->>out("parallel_map: {batch}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 42.2. Каналы (`channel`) для обмена сообщениями

Канал работает по принципу «не разделяй память — общайся по каналу»:

- `ch := Thread->>channel()` — создаёт буферизованный канал;
- `Thread->>send(ch, val)` — отправляет значение в канал;
- `Thread->>recv(ch)` — ждёт следующее значение (возвращает `val`);
- `Thread->>recv_timeout(ch, timeout_ms)` / `Thread->>try_recv(ch)` — возвращают `option` (`Some(val)` или `None`).

```malgorath
#[lang(3.4)]
forge::entry ["ChannelDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(15000)]

seal [purity: io, depth: 8] worker(in ch: any, in count: int): int
<{
    <mut> i: int := 1 ~cost(1);
    loopforge#counted(i <= count; i := i + 1)
    <{
        Thread->>send(ch, "msg_{i}"); ~cost(2)
        Thread->>sleep_ms(10); ~cost(1)
    }> ::end[loopforge];
    return count; ~cost(1)
}> ::end[worker];

seal [purity: io, depth: 8] main(): int
<{
    <imm> ch := Thread->>channel() ~cost(1);
    <imm> t := Thread->>spawn(worker, ch, 3) ~cost(5);

    <mut> k: int := 0 ~cost(1);
    loopforge#counted(k < 3; k := k + 1)
    <{
        <imm> msg := Thread->>recv(ch) ~cost(2);
        System->>out("Получено из канала: {msg}"); ~cost(2)
    }> ::end[loopforge];

    t->>join(); ~cost(1)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 42.3. Мьютекс (`mutex_new`, `mutex_get`, `mutex_set`)

Когда потокам всё же нужно безопасно читать и обновлять общее состояние, применяют мьютекс:

- `m := Thread->>mutex_new(initial_val)`
- `val := Thread->>mutex_get(m)` (или `mutex_lock`)
- `Thread->>mutex_set(m, new_val)` (или `mutex_unlock`)

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Забыли вызвать ->>join() у фонового потока — main завершится раньше работника,
// или передали файловый дескриптор (непригодный к пересылке между потоками)
<imm> t := Thread->>spawn(worker, ch, 3) ~cost(5);
return 0; ~cost(1)
```

**Стало (верно):**
```malgorath
<imm> t := Thread->>spawn(worker, ch, 3) ~cost(5);
<imm> done: int := t->>join() ~cost(2);
System->>out("Поток отработал ({done})"); ~cost(2)
```

---

## Задания

1. Разбейте подсчёт суммы квадратов чисел `1..10000` на 4 потока через `Thread->>spawn` и сложите результаты после `->>join()`.
2. Попробуйте прочитать из пустого канала через `Thread->>try_recv(ch)` и обработайте `None` в `match`.
3. Сравните удобство `Thread->>parallel_map` с обычным циклом для вычисления массива факториалов `[5, 6, 7, 8, 9, 10]`.
