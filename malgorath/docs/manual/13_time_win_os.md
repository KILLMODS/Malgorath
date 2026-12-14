# Глава 13. Время, система Win и OS

Зачем это нужно: чтобы делать паузы, замерять скорость, смотреть характеристики ПК и управлять системой.

## Библиотека Time@1.0

`Time->>sleep(секунды)` приостанавливает программу на заданное время.
Допускаются дробные числа, например `Time->>sleep(0.5)`.
Время сна не тратит шаги вычислений (`#[budget]`).

Также доступны:
- таймер `Time->>now()` и `Time->>elapsed(start)`;
- секундомер `start_stopwatch()`, `elapsed_stopwatch(id)`, `stop_stopwatch(id)`;
- дата и время ПК: `local_datetime()`, `date()`, `time()`, `timezone()`, `weekday()`.
Для чтения даты и времени ПК в `vault` нужно указать и `Time@1.0`, и `Win@1.0`.

## Чтение системы (Win) и управление (OS)

- `Win@1.0` только читает данные: `hardware_specs()`, `process_list()`, `uptime()`.
- `Win32@1.0` работает только на 32-битной цели, `Win64@1.0` только на 64-битной.
- `OS@1.0` управляет компьютером: запускает программы и скрипты (`OS->>start("a.mlg")`),
  качает файлы, завершает процессы, меняет переменные и настройки.

Для любого вызова `OS@1.0` нужны два условия:
1. В шапке программы указано `#[clearance(root)]`.
2. Программа запущена от имени администратора (root).
Иначе сработает защита `AccessDenied`.

## Пример кода

```malgorath
#[lang(3.0)]
forge::entry["time_win"];
vault<Program@1.0, System@1.0, Time@1.0, Win@1.0>::bind;
#[clearance(user)]
#[budget(60)]

open<imm> sw: int :=
    Time->>start_stopwatch() ~cost(1) ~mem(stack);
Time->>sleep(0.1);
open<imm> sec: double :=
    Time->>stop_stopwatch(sw) ~cost(1) ~mem(stack);

open<imm> info: map<string, string> :=
    Time->>local_info() ~cost(1) ~mem(heap);
open<imm> pc: map<string, string> :=
    Win->>hardware_specs() ~cost(1) ~mem(heap);

System->>echoln(System->>format("Дата: {}", info["date"]));
System->>echoln(
    System->>format("Ядер CPU: {}", pc["cpu_cores"])
);
System->>echoln(
    System->>format("Пауза длилась: {} с", sec)
);
```

## Что выведет программа

Выведет текущую дату, число ядер процессора и время паузы (около `0.1` с).
Пример работы с правами администратора и `OS` смотрите в `examples/27_os_root_admin.mlg`.

## Типичная ошибка

Попытка подключить `OS@1.0` с уровнем `#[clearance(user)]`.

Было (ошибка):

```malgorath
vault<Program@1.0, OS@1.0>::bind;
#[clearance(user)]
```

Стало (верно):

```malgorath
vault<Program@1.0, OS@1.0>::bind;
#[clearance(root)]
```

## Задания

1. Запустите `malgo-raf examples/26_time_stopwatch.mlg`.
2. Выведите свой часовой пояс функцией `Time->>timezone()`.
3. Проверьте `examples/27_os_root_admin.mlg` и посмотрите, что выведет `OS->>is_admin()`.
