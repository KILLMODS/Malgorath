# Глава 46. Графика (`Image`), окна (`Gui`), звук (`Audio`) и черепашья графика/графики (`Arrow`)

**Зачем это нужно:** не всё должно оставаться в текстовой консоли. Malgorath 3.4 включает четыре мультимедийных модуля: **`Image`** для генерации и обработки изображений, **`Gui`** для нативных окон, **`Audio`** для синтеза тонов и воспроизведения WAV и **`Arrow`** для векторной черепашьей графики, фракталов и научных графиков.

---

## 46.1. Обработка изображений (`Image`)

Модуль `Image` поддерживает форматы **PNG, BMP, JPEG, GIF**:

| Операция | Методы `Image->>...` |
|---|---|
| Создание и I/O | `new(w, h [, rgba])`, `open(path)`, `save(img, path)`, `to_bytes(img, fmt)`, `write_gif_anim(frames, path, delay_ms)`, `close(img)` |
| Информация и пиксели | `width(img)`, `height(img)`, `get_pixel(img, x, y)`, `set_pixel(img, x, y, r, g, b [, a])`, `palette(img, k)` |
| Фильтры | `grayscale`, `invert`, `brightness`, `contrast`, `blur`, `rotate90/180/270`, `rotate`, `flip_h`, `flip_v`, `crop`, `resize`, `overlay`, `set_alpha` |
| Рисование | `draw_line`, `draw_rect`, `draw_circle`, `flood_fill`, `draw_text` |

```malgorath
#[lang(3.4)]
forge::entry ["ImageDrawDemo"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(15000)]

seal [purity: io, depth: 8] main(): int
<{
    <imm> img := Image->>new(320, 240, [18, 22, 34, 255]) ~cost(5);
    defer Image->>close(img);

    Image->>draw_rect(img, 20, 20, 280, 200, [80, 180, 255, 255], false); ~cost(5)
    Image->>draw_circle(img, 160, 120, 60, [255, 190, 60, 255], true); ~cost(5)
    Image->>draw_text(img, 90, 200, "Malgorath 3.4", [255, 255, 255, 255], 2); ~cost(5)
    Image->>save(img, "card.png"); ~cost(5)

    System->>out("Сохранено card.png ({Image->>width(img)}x{Image->>height(img)})"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

---

## 46.2. Графические окна и диалоги (`Gui`)

`Gui` позволяет открывать системные диалоги и собирать оконные интерфейсы с компоновкой:
- **Диалоги:** `Gui->>msg_box(title, text [, kind])`, `Gui->>open_file([filter])`, `Gui->>save_file([filter])`, `Gui->>input_box(title, prompt)`, `Gui->>pick_folder()`, `Gui->>pick_color()`.
- **Виджеты и события:** `window`, `button`, `label`, `input`, `checkbox`, `radio`, `combobox`, `listbox`, `multiline`, `set_progress`, `set_slider`, `set_text` / `get_text`, `layout_grid` / `layout_row` / `layout_col`, `timer`, `poll_event`, `run_loop`.

---

## 46.3. Звук и синтез WAV (`Audio`)

Модуль `Audio` работает с аудиоустройствами (`list_devices`), воспроизведением файлов (`play`, `pause`, `resume`, `stop`, `set_volume`, `set_speed`, `position_ms`, `duration_ms`, `wait`), записью (`record_wav`) и генерацией чистых звуковых волн:
- `Audio->>tone(freq_hz, duration_ms [, waveform])` — воспроизводит тон (`"sine"`, `"square"`, `"saw"`, `"triangle"`);
- `Audio->>write_tone_wav(path, freq_hz, duration_ms [, waveform])` — сохраняет синтезированную ноту в `.wav`-файл.

---

## 46.4. Векторная графика, фракталы и графики (`Arrow`)

`Arrow` объединяет классическую черепашью графику, рекурсивные фракталы и построение диаграмм с экспортом в PNG/SVG:

```malgorath
#[lang(3.4)]
forge::entry ["ArrowFractalsAndCharts"];
vault<Time@1.0>::bind;
#[clearance(user)]
#[budget(25000)]

seal [purity: io, depth: 8] main(): int
<{
    // Черепашья графика на холсте (без обязательного GUI-окна на сервере)
    <imm> cv := Arrow->>canvas(600, 400) ~cost(5);
    Arrow->>bg("#10141e"); ~cost(1)
    Arrow->>pen_color("#38bdf8"); ~cost(1)
    Arrow->>pen_size(2); ~cost(1)

    // Снежинка Коха глубины 3 или звезда
    Arrow->>star(5, 80.0); ~cost(10)
    Arrow->>save("star.png"); ~cost(5)

    // Быстрый график столбчатой диаграммы и экспорт в SVG
    <imm> chart := Arrow->>canvas(640, 400) ~cost(5);
    Arrow->>plot_title("Производительность сборок (мс)"); ~cost(1)
    Arrow->>bar(["v3.1", "v3.2", "v3.3", "v3.4"], [120.0, 95.0, 74.0, 58.0]); ~cost(8)
    <imm> svg: string := Arrow->>to_svg() ~cost(3);
    System->>out("SVG сгенерирован ({svg->>len()} символов)"); ~cost(2)
    return 0; ~cost(1)
}> ::end[main];
```

Другие готовые команды `Arrow`: `koch`, `sierpinski`, `spirograph`, `mandala`, `mandelbrot`, `julia`, `plot`, `scatter`, `hist`, `pie`, `heatmap`, `bezier`.

---

## Типичная ошибка

**Было (ошибка):**
```malgorath
// Забыли закрыть буфер Image->>close(img) при генерации 500 миниатюр в цикле
// или указали цвет для Image без альфа-канала [r, g, b]
<imm> img := Image->>new(64, 64) ~cost(3);
```

**Стало (верно):**
```malgorath
<imm> img := Image->>new(64, 64, [0, 0, 0, 255]) ~cost(3);
defer Image->>close(img);
```

---

## Задания

1. Сгенерируйте градиентную картинку `128x128` через двойной цикл с `Image->>set_pixel`, примените `Image->>blur` и сохраните в `gradient.png`.
2. Синтезируйте три ноты (например, 440 Гц, 554 Гц и 659 Гц по 300 мс) в файлы через `Audio->>write_tone_wav`.
3. Постройте линейный график функции `y = x^2` на холсте `Arrow->>canvas(600, 400)` через `Arrow->>plot` и сохраните результат в файл `parabola.png`.
