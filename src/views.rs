//! Las pantallas. Solo dibujan a partir del estado; no cambian nada.

use crate::extras::Folder;
use crate::sys::{gb, Program};
use crate::ui::*;
use crate::{App, HISTORY};

pub const WIDTH: i32 = 900;
pub const HEIGHT: i32 = 600;
const SIDEBAR: i32 = 196;
/// borde izquierdo y ancho del contenido
const X: i32 = SIDEBAR + 24;
const W: i32 = WIDTH - SIDEBAR - 48;

// Controles nativos de la pantalla del asistente
pub const CHAT_LOG: Area = (X + 14, 134, W - 28, 372);
pub const CHAT_INPUT: Area = (X + 16, 544, W - 148, 22);

// Buscador de la pantalla Programas
pub const SEARCH_INPUT: Area = (X + W - 238, 91, 226, 22);

pub const STARTUP_ROWS: usize = 8;
pub const PROGRAM_ROWS: usize = 9;
pub const FOLDER_ROWS: usize = 9;
pub const NET_ROWS: usize = 5;

fn level(pct: f32) -> u32 {
    if pct >= 85.0 {
        BAD
    } else if pct >= 65.0 {
        WARN
    } else {
        ACCENT
    }
}

/// Tamaño legible: MB hasta 1 GB, después GB con un decimal.
pub fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1048576.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.0} MB")
    }
}

fn percent(v: f32) -> String {
    if v < 10.0 {
        format!("{v:.1}%")
    } else {
        format!("{v:.0}%")
    }
}

fn short(name: &str) -> &str {
    name.strip_suffix(".exe").unwrap_or(name)
}

pub fn draw(c: &mut Canvas, a: &App) {
    c.rect((0, 0, WIDTH, HEIGHT), 0, BG);
    sidebar(c, a);
    match a.page {
        Page::Summary => summary(c, a),
        Page::Programs => programs(c, a),
        Page::Storage => storage(c, a),
        Page::Folders => folders(c, a),
        Page::Network => network(c, a),
        Page::Startup => startup(c, a),
        Page::Assistant => assistant(c, a),
        Page::Settings => settings(c, a),
    }
    // aviso temporal, arriba a la derecha
    if !a.status.is_empty() {
        let width = (a.status.chars().count() as i32 * 7 + 32).clamp(180, 420);
        let area = (WIDTH - 24 - width, 26, width, 34);
        c.rect(area, 17, RAISED);
        c.text(c.fonts.small, TEXT, (area.0 + 14, area.1, width - 28, 34), CENTER, &a.status);
    }
}

fn sidebar(c: &mut Canvas, a: &App) {
    c.rect((0, 0, SIDEBAR, HEIGHT), 0, SIDE);
    c.text(c.fonts.title, TEXT, (56, 20, 130, 34), LEFT, "Marnitor");
    c.icon(18, 23, 28);

    let items = [
        (Page::Summary, "\u{E80F}", "Resumen"),
        (Page::Programs, "\u{E71D}", "Programas"),
        (Page::Network, "\u{E774}", "Red"),
        (Page::Storage, "\u{EDA2}", "Almacenamiento"),
        (Page::Startup, "\u{E7E8}", "Inicio"),
        (Page::Assistant, "\u{E8BD}", "Asistente IA"),
        (Page::Settings, "\u{E713}", "Ajustes"),
    ];
    for (i, (page, icon, label)) in items.into_iter().enumerate() {
        let area = (12, 82 + i as i32 * 46, SIDEBAR - 24, 40);
        let hover = c.clickable(area, Action::Go(page));
        // "Carpetas grandes" es parte de Almacenamiento
        let active = a.page == page || (a.page == Page::Folders && page == Page::Storage);
        if active || hover {
            c.rect(area, 10, if active { RAISED } else { CARD });
        }
        if active {
            c.rect((12, area.1 + 10, 3, 20), 1, ACCENT);
        }
        let color = if active { TEXT } else { MUTED };
        c.text(c.fonts.icon, if active { ACCENT } else { MUTED }, (28, area.1, 22, 40), LEFT, icon);
        c.text(if active { c.fonts.bold } else { c.fonts.normal }, color, (60, area.1, 120, 40), LEFT, label);
    }

    // estado general siempre visible; un clic lleva a donde está el problema
    let (free, total) = a.disk;
    let (color, label, action) = if a.cpu_temp.is_some_and(|t| t >= 90) {
        (BAD, "CPU muy caliente", Some(Action::ShowPrograms(true)))
    } else if a.ram.percent() >= 85.0 {
        (BAD, "RAM casi llena", Some(Action::ShowPrograms(false)))
    } else if a.cpu >= 85.0 {
        (WARN, "CPU muy ocupada", Some(Action::ShowPrograms(true)))
    } else if total > 0 && free * 10 < total {
        (WARN, "Disco casi lleno", Some(Action::Go(Page::Storage)))
    } else {
        (TEAL, "Todo en orden", None)
    };
    let area = (12, HEIGHT - 48, SIDEBAR - 24, 36);
    if action.is_some_and(|act| c.clickable(area, act)) {
        c.rect(area, 10, CARD);
    }
    c.dot(24, HEIGHT - 34, 8, color);
    c.text(c.fonts.small, MUTED, (42, HEIGHT - 41, 150, 22), LEFT, label);
}

fn header(c: &Canvas, title: &str, subtitle: &str) {
    c.text(c.fonts.title, TEXT, (X, 20, W, 34), LEFT, title);
    c.text(c.fonts.normal, MUTED, (X, 54, W, 22), LEFT, subtitle);
}

fn card(c: &Canvas, area: Area) {
    c.rect(area, 14, CARD);
}

/// Tarjeta que, con `action`, se ilumina al pasar el mouse y lleva una flecha.
fn panel(c: &mut Canvas, area: Area, action: Option<Action>) {
    let link = action.is_some();
    let hover = action.is_some_and(|act| c.clickable(area, act));
    c.rect(area, 14, if hover { CARD_HOVER } else { CARD });
    if link {
        let (x, y, w, _) = area;
        c.text(c.fonts.icon, if hover { TEXT } else { MUTED }, (x + w - 34, y + 8, 22, 26), CENTER, "\u{E76C}");
    }
}

#[allow(clippy::too_many_arguments)]
fn gauge(c: &mut Canvas, x: i32, title: &str, value: &str, pct: f32, color: u32, lines: (&str, &str), action: Option<Action>) {
    let w = (W - 24) / 3;
    panel(c, (x, 90, w, 196), action);
    c.text(c.fonts.bold, MUTED, (x + 16, 100, w - 50, 22), LEFT, title);
    c.ring(x + w / 2, 180, 50, pct, color);
    c.text(c.fonts.big, TEXT, (x, 160, w, 40), CENTER, value);
    c.text(c.fonts.small, MUTED, (x + 8, 240, w - 16, 20), CENTER, lines.0);
    c.text(c.fonts.small, TEXT, (x + 8, 259, w - 16, 20), CENTER, lines.1);
}

fn summary(c: &mut Canvas, a: &App) {
    header(c, "Resumen", "Cómo está tu equipo ahora mismo. Tocá una tarjeta para ver más.");
    let w = (W - 24) / 3;
    let second = X + w + 12;
    let third = X + 2 * (w + 12);

    // el programa que más consume, debajo de cada indicador
    let cpu_top = match a.by_cpu_list().first() {
        _ if !a.proc_meter.fresh => "Midiendo programas…".to_string(),
        Some(p) if p.cpu >= 1.0 => format!("Más: {} · {}", short(&p.name), percent(p.cpu)),
        _ => "Ningún programa destaca".to_string(),
    };
    gauge(c, X, "Procesador", &format!("{:.0}%", a.cpu), a.cpu, level(a.cpu), ("uso total", &cpu_top), Some(Action::ShowPrograms(true)));

    let used = format!("{:.1} de {:.1} GB", gb(a.ram.used()), gb(a.ram.total));
    let ram_top = a.procs.first().map_or(String::new(), |p| format!("Más: {} · {}", short(&p.name), size(p.bytes)));
    let ram = a.ram.percent();
    gauge(c, second, "Memoria", &format!("{ram:.0}%"), ram, level(ram), (&used, &ram_top), Some(Action::ShowPrograms(false)));

    let gpu = a.gpus.iter().find_map(|g| g.temp);
    let gpu_text = gpu.map_or("GPU sin sensor".to_string(), |t| format!("GPU {t:.0} °C"));
    match a.cpu_temp {
        Some(t) => {
            let color = if t >= 90 { BAD } else if t >= 75 { WARN } else { TEAL };
            let max = a.temp_history.iter().copied().fold(t as f32, f32::max);
            let peak = format!("Máxima en 2 min: {max:.0}°");
            gauge(c, third, "Temperatura", &format!("{t}°"), t as f32, color, (&gpu_text, &peak), None);
        }
        None => {
            let lines = if a.can_elevate { ("", "") } else { (gpu_text.as_str(), "") };
            gauge(c, third, "Temperatura", "—", 0.0, TEAL, lines, None);
            if a.can_elevate {
                c.button((third + 24, 246, w - 48, 30), "Ver temperatura", false, Some(Action::Elevate));
            }
        }
    }

    // historial de los últimos 2 minutos, con el valor actual en la leyenda
    card(c, (X, 298, W, 148));
    c.text(c.fonts.bold, MUTED, (X + 16, 306, 200, 22), LEFT, "Últimos 2 minutos");
    let mut legend = vec![(ACCENT, format!("CPU {:.0}%", a.cpu)), (TEAL, format!("RAM {ram:.0}%"))];
    if let Some(t) = a.cpu_temp {
        legend.push((WARN, format!("Temp {t}°")));
    }
    let mut lx = X + W - 16 - legend.len() as i32 * 86;
    for (color, label) in &legend {
        c.dot(lx, 313, 8, *color);
        c.text(c.fonts.small, MUTED, (lx + 14, 306, 70, 22), LEFT, label);
        lx += 86;
    }
    let chart = (X + 16, 340, W - 32, 92);
    for i in 0..3 {
        c.rect((chart.0, chart.1 + i * 46, chart.2, 1), 0, LINE);
    }
    c.line_chart(chart, &a.cpu_history, HISTORY, ACCENT);
    c.line_chart(chart, &a.ram_history, HISTORY, TEAL);
    // grados en la misma escala de 0 a 100
    c.line_chart(chart, &a.temp_history, HISTORY, WARN);

    // batería
    card(c, (X, 458, w, 118));
    c.text(c.fonts.bold, MUTED, (X + 16, 468, w - 32, 22), LEFT, "Batería");
    match a.battery {
        Some(b) => {
            if let Some((_, cycles)) = a.wear.filter(|w| w.1 > 0) {
                c.text(c.fonts.small, MUTED, (X + 16, 468, w - 32, 22), RIGHT, &format!("{cycles} ciclos"));
            }
            let color = if !b.plugged && b.percent <= 15 { BAD } else { TEAL };
            c.text(c.fonts.big, TEXT, (X + 16, 494, w - 32, 36), LEFT, &format!("{}%", b.percent));
            c.rect((X + 16, 536, w - 32, 6), 3, RAISED);
            c.rect((X + 16, 536, (w - 32) * b.percent as i32 / 100, 6), 3, color);
            let mut info = match (b.plugged, b.seconds_left) {
                (true, _) => "Enchufada".to_string(),
                (false, Some(s)) => format!("Quedan {} h {:02} min", s / 3600, s / 60 % 60),
                (false, None) => "En batería".to_string(),
            };
            if let Some((wear, _)) = a.wear {
                info += &format!(" · desgaste {wear}%");
            }
            c.text(c.fonts.small, MUTED, (X + 16, 548, w - 24, 20), LEFT, &info);
        }
        None => c.text(c.fonts.normal, MUTED, (X + 16, 500, w - 32, 30), LEFT, "Sin batería"),
    }

    // disco: lleva a Almacenamiento
    panel(c, (second, 458, w, 118), Some(Action::Go(Page::Storage)));
    c.text(c.fonts.bold, MUTED, (second + 16, 468, w - 50, 22), LEFT, "Disco");
    let (free, total) = a.disk;
    let full = if total == 0 { 0.0 } else { 100.0 - free as f32 * 100.0 / total as f32 };
    c.text(c.fonts.big, TEXT, (second + 16, 494, w - 32, 36), LEFT, &format!("{:.0} GB", gb(free)));
    c.rect((second + 16, 536, w - 32, 6), 3, RAISED);
    c.rect((second + 16, 536, ((w - 32) as f32 * full / 100.0) as i32, 6), 3, level(full));
    c.text(c.fonts.small, MUTED, (second + 16, 548, w - 24, 20), LEFT, &format!("libres de {:.0} GB", gb(total)));

    // acciones rápidas
    card(c, (third, 458, w, 118));
    let free_label = if a.freeing { "Liberando…" } else { "Liberar RAM" };
    c.button((third + 14, 473, w - 28, 40), free_label, true, (!a.freeing).then_some(Action::Free));
    c.button((third + 14, 521, w - 28, 40), "Pedir consejos", false, (!a.ai_busy).then_some(Action::Advice));
}

/// Dos pestañas: Memoria y Procesador.
fn tabs(c: &mut Canvas, by_cpu: bool) {
    let area = (X, 86, 240, 32);
    c.rect(area, 10, CARD);
    for (i, (label, cpu)) in [("Memoria", false), ("Procesador", true)].into_iter().enumerate() {
        let tab = (X + 3 + i as i32 * 117, 89, 117, 26);
        let active = cpu == by_cpu;
        let hover = !active && c.clickable(tab, Action::ShowPrograms(cpu));
        if active || hover {
            c.rect(tab, 8, if active { ACCENT } else { RAISED });
        }
        let color = if active { 0xFFFFFF } else if hover { TEXT } else { MUTED };
        c.text(c.fonts.bold, color, tab, CENTER, label);
    }
}

/// Inicial del nombre en un cuadrito, con un color fijo para cada nombre.
fn badge(c: &Canvas, x: i32, y: i32, name: &str) -> u32 {
    let colors = [ACCENT, TEAL, WARN, 0x4FA8FF, 0xE879C7];
    let color = colors[name.bytes().map(usize::from).sum::<usize>() % colors.len()];
    let initial = name.chars().next().unwrap_or('?').to_uppercase().to_string();
    c.rect((x, y, 30, 30), 9, RAISED);
    c.text(c.fonts.bold, color, (x, y, 30, 30), CENTER, &initial);
    color
}

/// Primera fila visible de una lista con desplazamiento.
fn first_row(scroll: usize, len: usize, rows: usize) -> usize {
    scroll.min(len.saturating_sub(rows))
}

fn programs(c: &mut Canvas, a: &App) {
    let list = a.program_list();
    let what = if a.by_cpu { "procesador" } else { "memoria" };
    let subtitle = if a.search.is_empty() {
        format!("{} programas, de los que más {what} usan a los que menos · rueda del mouse para ver más", list.len())
    } else {
        let plural = if list.len() == 1 { "" } else { "s" };
        format!("{} programa{plural} con \"{}\"", list.len(), a.search)
    };
    header(c, "Programas", &subtitle);
    tabs(c, a.by_cpu);
    // fondo del buscador (el cuadro de texto es un control de Windows)
    c.rect((X + W - 250, 86, 250, 32), 10, CARD);
    card(c, (X, 128, W, 448));
    if a.by_cpu && !a.proc_meter.fresh {
        c.text(c.fonts.normal, MUTED, (X, 300, W, 30), CENTER, "Midiendo…");
        return;
    }
    if list.is_empty() {
        c.text(c.fonts.normal, MUTED, (X, 300, W, 30), CENTER, "Ningún programa coincide");
        return;
    }
    let value = |p: &Program| if a.by_cpu { p.cpu as f64 } else { p.bytes as f64 };
    // la barra se compara con el que más usa de todos, no con el primero visible
    let max = list.iter().map(|p| value(p)).fold(1e-9, f64::max);
    let start = first_row(a.scroll, list.len(), PROGRAM_ROWS);
    for (i, p) in list.iter().skip(start).take(PROGRAM_ROWS).enumerate() {
        let y = 136 + i as i32 * 47;
        if i > 0 {
            c.rect((X + 16, y - 1, W - 32, 1), 0, LINE);
        }
        let color = badge(c, X + 16, y + 8, &p.name);
        c.text(c.fonts.bold, TEXT, (X + 60, y + 6, 200, 22), LEFT, short(&p.name));
        if p.count > 1 {
            c.text(c.fonts.small, MUTED, (X + 270, y + 6, 110, 22), RIGHT, &format!("{} procesos", p.count));
        }
        c.rect((X + 60, y + 32, 320, 4), 2, RAISED);
        c.rect((X + 60, y + 32, ((320.0 * value(p) / max) as i32).max(4), 4), 2, color);

        // el dato de la pestaña arriba; el otro, más chico, abajo
        let (main, other) = if a.by_cpu {
            (percent(p.cpu), size(p.bytes))
        } else {
            (size(p.bytes), format!("CPU {}", percent(p.cpu)))
        };
        c.text(c.fonts.normal, TEXT, (X + W - 220, y + 4, 100, 22), RIGHT, &main);
        if a.by_cpu || a.proc_meter.fresh {
            c.text(c.fonts.small, MUTED, (X + W - 220, y + 24, 100, 18), RIGHT, &other);
        }

        let button = (X + W - 100, y + 9, 84, 28);
        if p.closable {
            let hover = c.clickable(button, Action::Close(p.name.clone()));
            c.rect(button, 8, if hover { BAD } else { RAISED });
            c.text(c.fonts.small, if hover { 0xFFFFFF } else { TEXT }, button, CENTER, "Cerrar");
        } else {
            c.text(c.fonts.small, MUTED, button, CENTER, "de Windows");
        }
    }
}

/// Fila de la sección Almacenamiento; devuelve dónde va el botón.
fn storage_row(c: &Canvas, y: i32, title: &str, detail: &str) -> Area {
    card(c, (X, y, W, 54));
    c.text(c.fonts.bold, TEXT, (X + 20, y + 6, W - 200, 22), LEFT, title);
    c.text(c.fonts.small, MUTED, (X + 20, y + 28, W - 190, 20), LEFT, detail);
    (X + W - 140, y + 10, 120, 34)
}

fn storage(c: &mut Canvas, a: &App) {
    header(c, "Almacenamiento", "Espacio en tus discos y qué se puede liberar");
    let Some(s) = &a.storage else {
        card(c, (X, 90, W, 486));
        c.text(c.fonts.normal, MUTED, (X, 300, W, 30), CENTER, "Calculando…");
        return;
    };

    // discos
    let drives = &s.drives[..s.drives.len().min(3)];
    let height = 16 + drives.len().max(1) as i32 * 34;
    card(c, (X, 90, W, height));
    for (i, d) in drives.iter().enumerate() {
        let y = 98 + i as i32 * 34;
        let full = 100.0 - d.free as f32 * 100.0 / d.total as f32;
        c.text(c.fonts.icon, MUTED, (X + 20, y, 22, 34), LEFT, "\u{EDA2}");
        c.text(c.fonts.bold, TEXT, (X + 46, y, 40, 34), LEFT, &d.name);
        let bar = W - 360;
        c.rect((X + 92, y + 14, bar, 6), 3, RAISED);
        c.rect((X + 92, y + 14, (bar as f32 * full / 100.0) as i32, 6), 3, level(full));
        let text = format!("{} libres de {}", size(d.free), size(d.total));
        c.text(c.fonts.small, MUTED, (X + W - 250, y, 230, 34), RIGHT, &text);
    }

    let busy = a.cleaning || a.scanning;
    let wait = |label: &'static str| if a.cleaning { "…" } else { label };
    let mut y = 90 + height + 12;

    let files = |(n, b): (u32, u64)| {
        if n == 0 {
            "Nada para borrar: no hay archivos de más de un día.".to_string()
        } else {
            format!("{} en {n} archivos sin cambios hace más de un día", size(b))
        }
    };
    let button = storage_row(c, y, "Archivos temporales", &files(s.temp));
    c.button(button, wait("Limpiar"), false, (!busy && s.temp.0 > 0).then_some(Action::Clean(Folder::Temp)));
    y += 60;

    match s.windows_temp {
        Some(t) => {
            let button = storage_row(c, y, "Temporales de Windows", &files(t));
            c.button(button, wait("Limpiar"), false, (!busy && t.0 > 0).then_some(Action::Clean(Folder::WindowsTemp)));
        }
        None => {
            let button = storage_row(c, y, "Temporales de Windows", "Necesita permisos de administrador.");
            c.button(button, "Activar", false, Some(Action::Elevate));
        }
    }
    y += 60;

    let bin = match s.bin {
        Some((0, _)) => "Vacía.".to_string(),
        Some((n, b)) => format!("{} en {n} elementos", size(b)),
        None => "No se pudo consultar.".to_string(),
    };
    let button = storage_row(c, y, "Papelera de reciclaje", &bin);
    let full_bin = s.bin.is_some_and(|b| b.0 > 0);
    c.button(button, wait("Vaciar"), false, (!busy && full_bin).then_some(Action::EmptyBin));
    y += 60;

    let downloads = s.downloads.map_or("No se encontró la carpeta.".to_string(), |b| {
        format!("{} · revisá instaladores y archivos que ya no uses", size(b))
    });
    let button = storage_row(c, y, "Descargas", &downloads);
    c.button(button, "Abrir", false, s.downloads.is_some().then_some(Action::OpenDownloads));
    y += 60;

    let button = storage_row(c, y, "Carpetas grandes", "Qué ocupa más lugar en tu carpeta de usuario.");
    c.button(button, "Ver", false, Some(Action::Go(Page::Folders)));
    y += 60;

    let button = storage_row(c, y, "Más opciones de Windows", "Limpieza de actualizaciones viejas y otros archivos del sistema.");
    c.button(button, "Abrir", false, Some(Action::Open("ms-settings:storagesense")));
}

fn folders(c: &mut Canvas, a: &App) {
    header(c, "Carpetas grandes", &a.folder.display().to_string());
    c.button((X, 86, 100, 32), "‹ Volver", false, Some(Action::FolderUp));
    c.button((X + 110, 86, 200, 32), "Abrir en el Explorador", false, Some(Action::Explore));
    card(c, (X, 128, W, 448));
    let Some(items) = &a.folder_items else {
        c.text(c.fonts.normal, MUTED, (X, 290, W, 30), CENTER, "Calculando…");
        c.text(c.fonts.small, MUTED, (X, 318, W, 24), CENTER, "Las carpetas con muchos archivos pueden tardar unos segundos.");
        return;
    };
    let total: u64 = items.iter().map(|e| e.bytes).sum();
    c.text(c.fonts.bold, TEXT, (X + 320, 86, W - 320, 32), RIGHT, &format!("Total: {}", size(total)));
    if items.is_empty() {
        c.text(c.fonts.normal, MUTED, (X, 300, W, 30), CENTER, "Carpeta vacía");
        return;
    }
    let max = items.first().map_or(1, |e| e.bytes.max(1));
    let start = first_row(a.scroll, items.len(), FOLDER_ROWS);
    for (i, e) in items.iter().enumerate().skip(start).take(FOLDER_ROWS) {
        let row = (i - start) as i32;
        let y = 136 + row * 47;
        // las carpetas se pueden abrir para ver qué tienen adentro
        let area = (X + 6, y + 1, W - 12, 45);
        let hover = e.dir && c.clickable(area, Action::FolderOpen(i));
        if hover {
            c.rect(area, 10, CARD_HOVER);
        } else if row > 0 {
            c.rect((X + 16, y - 1, W - 32, 1), 0, LINE);
        }
        c.rect((X + 16, y + 8, 30, 30), 9, RAISED);
        let (icon, color) = if e.dir { ("\u{ED25}", WARN) } else { ("\u{E7C3}", MUTED) };
        c.text(c.fonts.icon, color, (X + 16, y + 8, 30, 30), CENTER, icon);
        c.text(c.fonts.bold, TEXT, (X + 60, y + 6, W - 260, 22), LEFT, &e.name);
        c.rect((X + 60, y + 32, 320, 4), 2, RAISED);
        c.rect((X + 60, y + 32, ((320 * e.bytes / max) as i32).max(4), 4), 2, if e.dir { ACCENT } else { TEAL });
        let pct = e.bytes as f64 * 100.0 / total.max(1) as f64;
        c.text(c.fonts.normal, TEXT, (X + W - 220, y + 4, 160, 22), RIGHT, &size(e.bytes));
        c.text(c.fonts.small, MUTED, (X + W - 220, y + 24, 160, 18), RIGHT, &format!("{pct:.0}% de esta carpeta"));
        if e.dir {
            c.text(c.fonts.icon, if hover { TEXT } else { MUTED }, (X + W - 46, y, 22, 46), CENTER, "\u{E76C}");
        }
    }
}

/// Velocidad en KB/s o MB/s.
fn speed(bytes: f64) -> String {
    if bytes >= 1048576.0 {
        format!("{:.1} MB/s", bytes / 1048576.0)
    } else {
        format!("{:.0} KB/s", bytes / 1024.0)
    }
}

fn network(c: &mut Canvas, a: &App) {
    header(c, "Red", "Velocidad de tu conexión y programas conectados a internet");
    let w = (W - 12) / 2;
    let stats = [
        (X, "Descarga", ACCENT, a.net.map(|n| (n.down, n.total_down))),
        (X + w + 12, "Subida", TEAL, a.net.map(|n| (n.up, n.total_up))),
    ];
    for (x, title, color, data) in stats {
        card(c, (x, 90, w, 96));
        c.dot(x + 16, 106, 8, color);
        c.text(c.fonts.bold, MUTED, (x + 30, 98, w - 46, 22), LEFT, title);
        let (now, mbps, total) = match data {
            // los planes de internet se miden en megabits: 1 byte = 8 bits
            Some((rate, total)) => (speed(rate), format!("{:.1} Mbps", rate * 8.0 / 1e6), format!("{} desde que se conectó", size(total))),
            None => ("…".into(), String::new(), "Midiendo…".into()),
        };
        c.text(c.fonts.big, TEXT, (x + 16, 122, w / 2, 36), LEFT, &now);
        c.text(c.fonts.normal, MUTED, (x + w / 2, 122, w / 2 - 16, 36), RIGHT, &mbps);
        c.text(c.fonts.small, MUTED, (x + 16, 160, w - 32, 20), LEFT, &total);
    }

    // gráfico con escala automática: el pico de los 2 minutos llega arriba
    card(c, (X, 198, W, 150));
    c.text(c.fonts.bold, MUTED, (X + 16, 206, 200, 22), LEFT, "Últimos 2 minutos");
    let peak = a.down_history.iter().chain(&a.up_history).copied().fold(0.0f32, f32::max).max(50.0 * 1024.0);
    c.text(c.fonts.small, MUTED, (X + W - 216, 206, 200, 22), RIGHT, &format!("arriba: {}", speed(peak as f64)));
    let chart = (X + 16, 238, W - 32, 96);
    for i in 0..3 {
        c.rect((chart.0, chart.1 + i * 48, chart.2, 1), 0, LINE);
    }
    let scale = |v: &Vec<f32>| v.iter().map(|x| x * 100.0 / peak).collect::<Vec<_>>();
    c.line_chart(chart, &scale(&a.down_history), HISTORY, ACCENT);
    c.line_chart(chart, &scale(&a.up_history), HISTORY, TEAL);

    // programas con conexiones abiertas
    card(c, (X, 360, W, 216));
    c.text(c.fonts.bold, MUTED, (X + 16, 368, 300, 22), LEFT, "Programas conectados");
    c.text(c.fonts.small, MUTED, (X + 300, 368, W - 316, 22), RIGHT, "Windows no informa cuánto usa cada uno; sí sus conexiones");
    if a.connected.is_empty() {
        c.text(c.fonts.normal, MUTED, (X, 450, W, 30), CENTER, "Ningún programa conectado");
        return;
    }
    let most = a.connected.first().map_or(1, |p| p.1.max(1));
    let start = first_row(a.scroll, a.connected.len(), NET_ROWS);
    for (row, (name, n)) in a.connected.iter().skip(start).take(NET_ROWS).enumerate() {
        let y = 396 + row as i32 * 36;
        let color = badge(c, X + 16, y + 3, name);
        c.text(c.fonts.bold, TEXT, (X + 60, y, 260, 36), LEFT, short(name));
        c.rect((X + 330, y + 16, 240, 4), 2, RAISED);
        c.rect((X + 330, y + 16, (240 * *n / most) as i32, 4), 2, color);
        let label = if *n == 1 { "1 conexión".to_string() } else { format!("{n} conexiones") };
        c.text(c.fonts.small, MUTED, (X + W - 136, y, 120, 36), RIGHT, &label);
    }
}

fn startup(c: &mut Canvas, a: &App) {
    header(c, "Inicio de Windows", "Apagá lo que no necesitás al encender. No se borra nada.");
    card(c, (X, 90, W, 460));
    if a.startup.is_empty() {
        c.text(c.fonts.normal, MUTED, (X, 280, W, 30), CENTER, "No hay programas de inicio");
        return;
    }
    let shown = a.startup.iter().enumerate().skip(a.scroll).take(STARTUP_ROWS);
    for (row, (i, s)) in shown.enumerate() {
        let y = 100 + row as i32 * 55;
        if row > 0 {
            c.rect((X + 16, y - 1, W - 32, 1), 0, LINE);
        }
        let name = s.name.strip_suffix(".lnk").unwrap_or(&s.name);
        // algunas entradas llevan un identificador largo al final
        let name = name.split_once("_A9").map_or(name, |(n, _)| n);
        let locked = s.machine && !a.admin;
        c.text(c.fonts.bold, TEXT, (X + 20, y + 6, W - 110, 22), LEFT, name);
        let scope = match (s.machine, locked) {
            (_, true) => "Para todos los usuarios · requiere administrador",
            (true, false) => "Para todos los usuarios",
            (false, _) => "Solo tu usuario",
        };
        c.text(c.fonts.small, MUTED, (X + 20, y + 28, W - 110, 20), LEFT, scope);
        c.toggle(X + W - 60, y + 16, s.enabled, (!locked).then_some(Action::ToggleStartup(i)));
    }
    if a.startup.len() > STARTUP_ROWS {
        let more = format!("{} en total · usá la rueda del mouse para ver el resto", a.startup.len());
        c.text(c.fonts.small, MUTED, (X, 558, W, 24), CENTER, &more);
    }
}

fn assistant(c: &mut Canvas, a: &App) {
    header(c, "Asistente IA", "Preguntale a DeepSeek sobre el estado de tu equipo");
    let chips = [
        ("Analizar mi PC", "Analizá el estado actual de mi PC y dame hasta 3 recomendaciones."),
        ("¿Por qué está lenta?", "Siento lenta la PC. Según estos datos, ¿cuál puede ser la causa?"),
        ("¿Qué puedo cerrar?", "¿Qué programas de la lista conviene cerrar para liberar memoria?"),
    ];
    let mut x = X;
    for (label, question) in chips {
        let width = label.chars().count() as i32 * 8 + 28;
        c.button((x, 86, width, 30), label, false, (!a.ai_busy).then_some(Action::Ask(question)));
        x += width + 8;
    }

    card(c, (X, 126, W, 388));
    if a.chat_empty {
        c.text(c.fonts.title, TEXT, (X, 270, W, 36), CENTER, "¿En qué te ayudo?");
        let hint = if a.has_key {
            "Elegí una sugerencia o escribí tu pregunta abajo."
        } else {
            "Pegá tu clave de DeepSeek (empieza con sk-) abajo y pulsá Enviar.\nSe guarda cifrada en esta PC."
        };
        c.paragraph(c.fonts.normal, MUTED, (X + 60, 312, W - 120, 60), CENTER, hint);
    }

    card(c, (X, 534, W - 108, 42));
    let label = if a.ai_busy { "…" } else { "Enviar" };
    c.button((X + W - 96, 534, 96, 42), label, true, (!a.ai_busy).then_some(Action::Send));
}

fn setting(c: &Canvas, y: i32, title: &str, detail: &str) {
    card(c, (X, y, W, 74));
    c.text(c.fonts.bold, TEXT, (X + 20, y + 14, W - 200, 22), LEFT, title);
    c.text(c.fonts.small, MUTED, (X + 20, y + 40, W - 190, 20), LEFT, detail);
}

fn settings(c: &mut Canvas, a: &App) {
    header(c, "Ajustes", "Opciones de Marnitor");
    let right = X + W - 140;

    setting(c, 90, "Arrancar con Windows", "Se abre oculto, solo con el icono junto al reloj.");
    c.toggle(X + W - 60, 116, a.autostart, Some(Action::Autostart));

    let (detail, state) = if a.cpu_temp.is_some() {
        ("Leyendo el sensor del procesador.", Some("Activa"))
    } else if a.can_elevate {
        ("Necesita permisos de administrador.", None)
    } else {
        ("No disponible en este equipo.", Some("Sin sensor"))
    };
    setting(c, 176, "Temperatura de CPU", detail);
    match state {
        Some(s) => c.text(c.fonts.bold, TEAL, (right, 176, 120, 74), RIGHT, s),
        None => c.button((right, 195, 120, 36), "Activar", true, Some(Action::Elevate)),
    }

    let key = if a.has_key { "Guardada. Para cambiarla, pegá otra en el asistente." } else { "Sin configurar." };
    setting(c, 262, "Clave de DeepSeek", key);
    c.button((right, 281, 120, 36), "Abrir asistente", false, Some(Action::Go(Page::Assistant)));

    setting(c, 348, "Salir de Marnitor", "La X de la ventana solo la oculta.");
    c.button((right, 367, 120, 36), "Salir", false, Some(Action::Quit));
}
