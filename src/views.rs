//! Las pantallas. Solo dibujan a partir del estado; no cambian nada.

use crate::sys::gb;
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

pub const STARTUP_ROWS: usize = 8;

fn level(pct: f32) -> u32 {
    if pct >= 85.0 {
        BAD
    } else if pct >= 65.0 {
        WARN
    } else {
        ACCENT
    }
}

pub fn draw(c: &mut Canvas, a: &App) {
    c.rect((0, 0, WIDTH, HEIGHT), 0, BG);
    sidebar(c, a);
    match a.page {
        Page::Summary => summary(c, a),
        Page::Programs => programs(c, a),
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
        (Page::Startup, "\u{E7E8}", "Inicio"),
        (Page::Assistant, "\u{E8BD}", "Asistente IA"),
        (Page::Settings, "\u{E713}", "Ajustes"),
    ];
    for (i, (page, icon, label)) in items.into_iter().enumerate() {
        let area = (12, 82 + i as i32 * 46, SIDEBAR - 24, 40);
        let hover = c.clickable(area, Action::Go(page));
        let active = a.page == page;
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

    // estado general siempre visible
    let (color, label) = if a.cpu_temp.is_some_and(|t| t >= 90) {
        (BAD, "CPU muy caliente")
    } else if a.ram.percent() >= 85.0 {
        (BAD, "RAM casi llena")
    } else if a.cpu >= 85.0 {
        (WARN, "CPU muy ocupada")
    } else {
        (TEAL, "Todo en orden")
    };
    c.dot(24, HEIGHT - 33, 8, color);
    c.text(c.fonts.small, MUTED, (42, HEIGHT - 40, 150, 22), LEFT, label);
}

fn header(c: &Canvas, title: &str, subtitle: &str) {
    c.text(c.fonts.title, TEXT, (X, 20, W, 34), LEFT, title);
    c.text(c.fonts.normal, MUTED, (X, 54, W, 22), LEFT, subtitle);
}

fn card(c: &Canvas, area: Area) {
    c.rect(area, 14, CARD);
}

fn gauge(c: &Canvas, x: i32, title: &str, value: &str, pct: f32, color: u32, detail: &str) {
    let w = (W - 24) / 3;
    card(c, (x, 90, w, 196));
    c.text(c.fonts.bold, MUTED, (x + 16, 100, w - 32, 22), LEFT, title);
    c.ring(x + w / 2, 184, 52, pct, color);
    c.text(c.fonts.big, TEXT, (x, 164, w, 40), CENTER, value);
    c.text(c.fonts.small, MUTED, (x + 8, 252, w - 16, 22), CENTER, detail);
}

fn summary(c: &mut Canvas, a: &App) {
    header(c, "Resumen", "Cómo está tu equipo ahora mismo");
    let w = (W - 24) / 3;
    let second = X + w + 12;
    let third = X + 2 * (w + 12);

    gauge(c, X, "Procesador", &format!("{:.0}%", a.cpu), a.cpu, level(a.cpu), "uso de CPU");
    let used = format!("{:.1} de {:.1} GB", gb(a.ram.used()), gb(a.ram.total));
    gauge(c, second, "Memoria", &format!("{:.0}%", a.ram.percent()), a.ram.percent(), level(a.ram.percent()), &used);

    let gpu = a.gpus.iter().find_map(|g| g.temp);
    let gpu_text = gpu.map_or("GPU sin sensor".to_string(), |t| format!("GPU {t:.0} °C"));
    match a.cpu_temp {
        Some(t) => {
            let color = if t >= 90 { BAD } else if t >= 75 { WARN } else { TEAL };
            gauge(c, third, "Temperatura", &format!("{t}°"), t as f32, color, &gpu_text);
        }
        None => {
            gauge(c, third, "Temperatura", "—", 0.0, TEAL, if a.can_elevate { "" } else { &gpu_text });
            if a.can_elevate {
                c.button((third + 24, 246, w - 48, 30), "Ver temperatura", false, Some(Action::Elevate));
            }
        }
    }

    // historial de los últimos 2 minutos
    card(c, (X, 298, W, 148));
    c.text(c.fonts.bold, MUTED, (X + 16, 306, 200, 22), LEFT, "Últimos 2 minutos");
    c.dot(X + W - 150, 313, 8, ACCENT);
    c.text(c.fonts.small, MUTED, (X + W - 136, 306, 40, 22), LEFT, "CPU");
    c.dot(X + W - 82, 313, 8, TEAL);
    c.text(c.fonts.small, MUTED, (X + W - 68, 306, 60, 22), LEFT, "RAM");
    let chart = (X + 16, 340, W - 32, 92);
    for i in 0..3 {
        c.rect((chart.0, chart.1 + i * 46, chart.2, 1), 0, LINE);
    }
    c.line_chart(chart, &a.cpu_history, HISTORY, ACCENT);
    c.line_chart(chart, &a.ram_history, HISTORY, TEAL);

    // batería
    card(c, (X, 458, w, 118));
    c.text(c.fonts.bold, MUTED, (X + 16, 468, w - 32, 22), LEFT, "Batería");
    match a.battery {
        Some(b) => {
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

    // disco
    card(c, (second, 458, w, 118));
    c.text(c.fonts.bold, MUTED, (second + 16, 468, w - 32, 22), LEFT, "Disco");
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

fn programs(c: &mut Canvas, a: &App) {
    header(c, "Programas", "Los que más memoria usan ahora (valores aproximados)");
    card(c, (X, 90, W, 486));
    let max = a.top.first().map_or(1, |p| p.bytes.max(1));
    let colors = [ACCENT, TEAL, WARN, 0x4FA8FF, 0xE879C7];
    for (i, p) in a.top.iter().enumerate() {
        let y = 98 + i as i32 * 47;
        if i > 0 {
            c.rect((X + 16, y - 1, W - 32, 1), 0, LINE);
        }
        let color = colors[p.name.bytes().map(usize::from).sum::<usize>() % colors.len()];
        let initial = p.name.chars().next().unwrap_or('?').to_uppercase().to_string();
        c.rect((X + 16, y + 8, 30, 30), 9, RAISED);
        c.text(c.fonts.bold, color, (X + 16, y + 8, 30, 30), CENTER, &initial);
        let name = p.name.strip_suffix(".exe").unwrap_or(&p.name);
        c.text(c.fonts.bold, TEXT, (X + 60, y + 6, 250, 22), LEFT, name);
        c.rect((X + 60, y + 32, 320, 4), 2, RAISED);
        c.rect((X + 60, y + 32, (320 * p.bytes / max).max(4) as i32, 4), 2, color);
        let mb = p.bytes as f64 / 1048576.0;
        let size = if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") };
        c.text(c.fonts.normal, TEXT, (X + W - 220, y, 100, 46), RIGHT, &size);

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
    header(c, "Ajustes", "Opciones y mantenimiento");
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

    setting(c, 262, "Limpiar temporales", "Borra archivos temporales viejos. Pregunta antes.");
    let label = if a.cleaning { "Buscando…" } else { "Limpiar" };
    c.button((right, 281, 120, 36), label, false, (!a.cleaning).then_some(Action::Clean));

    let key = if a.has_key { "Guardada. Para cambiarla, pegá otra en el asistente." } else { "Sin configurar." };
    setting(c, 348, "Clave de DeepSeek", key);
    c.button((right, 367, 120, 36), "Abrir asistente", false, Some(Action::Go(Page::Assistant)));

    setting(c, 434, "Salir de Marnitor", "La X de la ventana solo la oculta.");
    c.button((right, 453, 120, 36), "Salir", false, Some(Action::Quit));
}
