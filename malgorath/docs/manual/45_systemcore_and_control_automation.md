# Глава 45. Системный аудит (`SystemCore`) и автоматизация устройств (`Control` и ADB)

**Зачем это нужно:** утилитам мониторинга и администрирования нужно читать данные о процессоре, оперативной памяти и дисках (`SystemCore`), а сценариям тестирования UI и автоматизации — управлять буфером обмена, окнами, вводом клавиатуры/мыши и подключёнными Android-устройствами по ADB (`Control`).

---

## 45.1. Диагностика железа и ресурсов (`SystemCore`)

Подключается через `vault<SystemCore@1.0>::bind;` (требуется допуск `#[clearance(user)]` или выше):

| Метод | Возвращаемые данные |
|---|---|
| `SystemCore->>cpu_info()` | Модель CPU, число ядер, частота, общая загрузка |
| `SystemCore->>cpu_cores()` | Количество логических ядер |
| `SystemCore->>ram_info()` | Общая, занятая и свободная оперативная память + swap |
| `SystemCore->>ram_total_mb()` / `ram_used_mb()` | Объём ОЗУ в мегабайтах |
| `SystemCore->>disk_info()` | Массив дисков с точками монтирования и свободным местом |
| `SystemCore->>process_memory()` / `process_pid()` | Потребление ОЗУ текущим процессом Malgorath и его PID |
| `SystemCore->>system_dirs()` | Пути к системным и домашним каталогам |

```malgorath
#[lang(3.4)]
forge::entry ["SystemAuditDemo"];
vault<SystemCore@1.0>::bind;
#[clearance(user)]
#[budget(10000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> cpu := SystemCore->>cpu_info() ~cost(3);
    <imm> total_ram: int := SystemCore->>ram_total_mb() ~cost(2);
    <imm> used_ram: int := SystemCore->>ram_used_mb() ~cost(2);
    <imm> disks := SystemCore->>disk_info() ~cost(3);

    System->>out("CPU: {cpu}"); ~cost(2)
    System->>out("RAM: {used_ram} МБ / {total_ram} МБ"); ~cost(2)
    System->>out("Найдено разделов диска: {disks->>len()}"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 45.2. Модуль `Control`: автоматизация рабочего стола и защитные предохранители

Модуль `Control` позволяет автоматизировать рутинные действия на рабочем столе и содержит встроенные предохранители от случайного перехвата управления:
- `Control->>set_dry_run(true)` — режим «без реальных нажатий» (проверка сценария без побочных эффектов);
- `Control->>set_failsafe(true)` — аварийная остановка при отведении курсора в угол экрана `(0, 0)`;
- `Control->>set_rate_limit(ms)` и `Control->>set_audit_log(path)` — ограничение скорости и аудит каждого действия.

Основные группы методов `Control`:
- **Мышь и экран:** `mouse_pos()`, `mouse_move(x, y)`, `mouse_click(btn)`, `double_click()`, `mouse_drag(...)`, `screen_size()`, `pixel_color(x, y)`.
- **Клавиатура и макросы:** `type_text(text)`, `key_press(key)`, `hotkey(keys_arr)`, `macro_start()` / `macro_stop()`.
- **Окна, буфер обмена и система:** `window_list()`, `window_find(title)`, `window_activate(hwnd)`, `window_move(...)`, `clipboard_get()`, `clipboard_set(text)`, `notify(title, text)`, `drives()`, `battery()`, `net_interfaces()`.

---

## 45.3. Автоматизация Android по ADB (`Control->>adb_*`)

Если на компьютере установлен `adb` (Android Debug Bridge), те же скрипты Malgorath могут управлять смартфоном или эмулятором:
- `Control->>adb_devices()` — список подключённых устройств;
- `Control->>adb_connect(addr)` / `adb_disconnect(addr)`;
- `Control->>adb_shell(cmd)` / `adb_install(apk)` / `adb_uninstall(pkg)`;
- `Control->>adb_push(src, dst)` / `adb_pull(src, dst)`;
- `Control->>adb_tap(x, y)` / `adb_swipe(x1, y1, x2, y2, ms)` / `adb_text(str)` / `adb_keyevent(code)`;
- `Control->>adb_screencap(out_png)` / `adb_logcat()`.

```malgorath
#[lang(3.4)]
forge::entry ["ControlSafeDemo"];
vault<Time@1.0>::bind;
#[clearance(kernel)]
#[budget(10000)]

seal [purity: system, depth: 8] main(): int
<{
    Control->>set_dry_run(true); ~cost(1)
    Control->>set_failsafe(true); ~cost(1)

    System->>out("Размер экрана: {Control->>screen_size()}"); ~cost(2)
    System->>out("Диски: {Control->>drives()}"); ~cost(2)
    // В режиме dry_run команда только логируется и не кликает по экрану
    Control->>mouse_move(200, 200); ~cost(2)
    Control->>type_text("Hello from Malgorath!"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Запустили скрипт кликов по экрану без dry_run и без failsafe
// — при ошибке координат мышь трудно остановить вручную
Control->>mouse_move(10, 10); ~cost(2)
Control->>mouse_click("left"); ~cost(2)
```

**Стало (верно):**
```malgorath
Control->>set_failsafe(true); ~cost(1)
Control->>set_rate_limit(100); ~cost(1)
// Сначала отладьте сценарий с dry_run(true), затем переключайте на false
Control->>set_dry_run(true); ~cost(1)
Control->>mouse_move(10, 10); ~cost(2)
```

---

## Задания

1. Напишите программу мониторинга, которая считывает `SystemCore->>ram_total_mb()`, `ram_used_mb()` и вычисляет процент занятой памяти.
2. Запросите список открытых окон (`Control->>window_list()`), отфильтруйте заголовки и сохраните отчёт в буфер обмена (`Control->>clipboard_set`).
3. С включённым `Control->>set_dry_run(true)` опишите последовательность из 3 действий (`mouse_move`, `mouse_click`, `type_text`) для заполнения тестовой формы.
