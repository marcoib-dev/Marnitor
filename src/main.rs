//! Marnitor: monitor liviano para Windows (Win32 + GDI, sin frameworks).
#![windows_subsystem = "windows"]

mod ai;
mod apps;
mod extras;
mod net;
mod sys;
mod temp;
mod tray;
mod ui;
mod views;

use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::Relaxed};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcess};
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use sys::{gb, wide};
use ui::{colorref, px, Action, Area, Canvas, Fonts, Page, DPI};
use views::{HEIGHT, WIDTH};

// Mensajes que los hilos de trabajo envían a la ventana
const WM_AI_DONE: u32 = WM_APP + 1;
const WM_FREE_DONE: u32 = WM_APP + 2;
const WM_CLOSE_DONE: u32 = WM_APP + 3;
const WM_SCAN_DONE: u32 = WM_APP + 4;
const WM_CLEAN_DONE: u32 = WM_APP + 5;
/// otra copia pide que se muestre la ventana
const WM_SHOWME: u32 = WM_APP + 6;
const WM_STORAGE_DONE: u32 = WM_APP + 7;
const WM_BIN_DONE: u32 = WM_APP + 8;
const WM_FOLDER_DONE: u32 = WM_APP + 9;
const TIMER: usize = 1;
const INTERVAL_MS: u32 = 2000;

/// muestras del gráfico (una cada 2 s)
const HISTORY: usize = 60;

static EDIT_BRUSH: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(u32::MAX);

#[derive(Default)]
struct App {
    log: isize,
    input: isize,
    fonts: Fonts,
    page: Page,
    hover: Option<Action>,
    /// zonas clicables del último dibujo
    hits: Vec<(Area, Action)>,
    cpu_history: Vec<f32>,
    ram_history: Vec<f32>,
    startup: Vec<apps::Startup>,
    scroll: usize,
    admin: bool,
    autostart: bool,
    has_key: bool,
    chat_empty: bool,
    cpu_meter: sys::CpuMeter,
    cpu: f32,
    sensor: Option<temp::CpuSensor>,
    cpu_temp: Option<u32>,
    /// hay driver pero falta ejecutar como administrador
    can_elevate: bool,
    ram: sys::Ram,
    gpus: Vec<sys::Gpu>,
    proc_meter: sys::ProcMeter,
    /// todos los programas, ordenados por memoria
    procs: Vec<sys::Program>,
    /// texto del buscador de Programas, en minúsculas
    search: String,
    search_box: isize,
    net_meter: net::NetMeter,
    net: Option<net::Rate>,
    down_history: Vec<f32>,
    up_history: Vec<f32>,
    connected: Vec<(String, u32)>,
    /// carpeta que se ve en "Carpetas grandes" y su contenido (None mientras se calcula)
    folder: std::path::PathBuf,
    folder_items: Option<Vec<extras::Entry>>,
    /// la lista de Programas va ordenada por CPU en vez de memoria
    by_cpu: bool,
    temp_history: Vec<f32>,
    storage: Option<extras::Storage>,
    scanning: bool,
    battery: Option<extras::Battery>,
    wear: Option<(u32, u32)>,
    disk: (u64, u64),
    status_age: u32,
    cleaning: bool,
    closing: bool,
    hot_samples: u32,
    /// segundos de vida del programa en los que se dio cada aviso
    alerted: [Option<std::time::Instant>; 3],
    status: String,
    history: Vec<(&'static str, String)>,
    ai_busy: bool,
    freeing: bool,
    ticks: u32,
}

thread_local!(static APP: RefCell<App> = RefCell::new(App::default()));

/// Acceso breve al estado. No llamar a Win32 que envíe mensajes dentro del cierre.
fn with<R>(f: impl FnOnce(&mut App) -> R) -> R {
    APP.with(|a| f(&mut a.borrow_mut()))
}

impl App {
    /// Con la ventana oculta solo se mide lo necesario para el icono y los avisos.
    fn refresh(&mut self, visible: bool) {
        self.cpu = self.cpu_meter.sample();
        self.cpu_temp = self.sensor.as_ref().and_then(|s| s.read());
        self.ram = sys::Ram::read();
        self.battery = extras::battery();
        // lo más caro se mide cada 10 s; la GPU solo sigue si tiene sensor
        if visible && self.ticks % 5 == 0 {
            self.disk = extras::disk();
        }
        // en Programas cada 2 s; si la medición anterior es vieja, se repite enseguida
        let programs = self.page == Page::Programs || !self.proc_meter.fresh;
        if visible && (self.ticks % 5 == 0 || programs) {
            self.procs = self.proc_meter.sample();
        }
        if visible {
            self.net = self.net_meter.sample();
        }
        if visible && self.page == Page::Network {
            self.connected = net::connected_programs();
        }
        if self.ticks == 0 || (visible && self.gpus.iter().any(|g| g.temp.is_some())) {
            self.gpus = sys::gpus();
        }
        self.ticks = self.ticks.wrapping_add(1);
        let temp = self.cpu_temp.map(|t| t as f32);
        let series = [
            (&mut self.cpu_history, Some(self.cpu)),
            (&mut self.ram_history, Some(self.ram.percent())),
            (&mut self.temp_history, temp),
            (&mut self.down_history, self.net.map(|n| n.down as f32)),
            (&mut self.up_history, self.net.map(|n| n.up as f32)),
        ];
        for (history, value) in series {
            let Some(value) = value else { continue };
            if history.len() == HISTORY {
                history.remove(0);
            }
            history.push(value);
        }
        // los mensajes se borran solos a los 20 s
        if !self.status.is_empty() && !self.ai_busy && !self.cleaning && !self.closing {
            self.status_age += 1;
            if self.status_age > 10 {
                self.status.clear();
            }
        }
    }

    fn say(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_age = 0;
    }

    fn tooltip(&self) -> String {
        let temp = self.cpu_temp.map_or(String::new(), |t| format!(" · {t} °C"));
        format!("CPU {:.0}%{temp} · RAM {:.0}%", self.cpu, self.ram.percent())
    }

    /// Devuelve el aviso a mostrar, si corresponde. Cada tipo, cada 10 minutos.
    fn alert(&mut self) -> Option<String> {
        self.hot_samples = if self.cpu_temp.is_some_and(|t| t >= 90) { self.hot_samples + 1 } else { 0 };
        let active = [
            // 5 muestras seguidas: un pico corto no cuenta
            (self.hot_samples >= 5).then(|| format!("La CPU lleva un rato a {} °C.", self.cpu_temp.unwrap_or(0))),
            (self.ram.percent() >= 90.0).then(|| format!("La memoria RAM está al {:.0}%.", self.ram.percent())),
            self.battery
                .filter(|b| !b.plugged && b.percent <= 15)
                .map(|b| format!("Queda {}% de batería.", b.percent)),
        ];
        for (i, msg) in active.into_iter().enumerate() {
            let Some(msg) = msg else { continue };
            if self.alerted[i].is_none_or(|t| t.elapsed().as_secs() >= 600) {
                self.alerted[i] = Some(std::time::Instant::now());
                return Some(msg);
            }
        }
        None
    }
    fn system_prompt(&self) -> String {
        let mut s = format!(
            "Sos el asistente de Marnitor, un monitor de una PC con Windows. Respondé en español, \
             breve, en texto plano sin markdown. Da consejos concretos y seguros; no recomiendes \
             cerrar procesos del sistema ni 'limpiadores'. Marnitor permite cerrar programas (sección Programas), \
             elegir cuáles arrancan con Windows (sección Inicio) y liberar espacio en disco: temporales, papelera \
             (sección Almacenamiento). No inventes datos que no estén acá.\n\
             Estado actual:\nCPU: {:.0}% de uso (temperatura: {})\n\
             RAM: {:.1} de {:.1} GB usados ({:.0}%)\n",
            self.cpu,
            self.cpu_temp.map_or("no disponible".into(), |t| format!("{t} °C")),
            gb(self.ram.used()),
            gb(self.ram.total),
            self.ram.percent()
        );
        for g in &self.gpus {
            let t = g.temp.map_or("sin sensor".into(), |t| format!("{t:.0} °C"));
            s += &format!("GPU: {} ({t})\n", g.name);
        }
        s += &format!("Disco: {:.0} GB libres de {:.0} GB\n", gb(self.disk.0), gb(self.disk.1));
        if let Some(b) = self.battery {
            let ac = if b.plugged { "enchufada" } else { "sin enchufar" };
            let wear = self.wear.map_or(String::new(), |(w, _)| format!(", desgaste {w}%"));
            s += &format!("Batería: {}% ({ac}{wear})\n", b.percent);
        }
        s += "Programas que más memoria usan:\n";
        for p in self.procs.iter().take(5) {
            s += &format!("- {}: {:.0} MB\n", p.name, p.bytes as f64 / 1048576.0);
        }
        if self.proc_meter.fresh {
            s += "Programas que más CPU usan (% del total):\n";
            for p in self.by_cpu_list().into_iter().take(5).filter(|p| p.cpu >= 0.5) {
                s += &format!("- {}: {:.0}%\n", p.name, p.cpu);
            }
        }
        if let Some(n) = self.net {
            s += &format!("Red: bajando {}/s, subiendo {}/s\n", views::size(n.down as u64), views::size(n.up as u64));
        }
        s
    }

    fn by_cpu_list(&self) -> Vec<&sys::Program> {
        let mut v: Vec<_> = self.procs.iter().collect();
        v.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        v
    }

    /// Lo que muestra la pantalla Programas: filtrado por el buscador y ordenado según la pestaña.
    fn program_list(&self) -> Vec<&sys::Program> {
        let mut v = if self.by_cpu { self.by_cpu_list() } else { self.procs.iter().collect() };
        if !self.search.is_empty() {
            v.retain(|p| p.name.to_lowercase().contains(&self.search));
        }
        v
    }

    /// Cuántas filas tiene la lista que se está viendo y cuántas entran.
    fn list_size(&self) -> (usize, usize) {
        match self.page {
            Page::Startup => (self.startup.len(), views::STARTUP_ROWS),
            Page::Programs => (self.program_list().len(), views::PROGRAM_ROWS),
            Page::Folders => (self.folder_items.as_ref().map_or(0, |v| v.len()), views::FOLDER_ROWS),
            Page::Network => (self.connected.len(), views::NET_ROWS),
            _ => (0, 0),
        }
    }
}

// ---------- Dibujo ----------

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let screen = BeginPaint(hwnd, &mut ps);
    // doble búfer para que no parpadee
    let dc = CreateCompatibleDC(screen);
    let bmp = CreateCompatibleBitmap(screen, px(WIDTH), px(HEIGHT));
    let old = SelectObject(dc, bmp);
    let old_font = SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
    with(|a| {
        // se sacan para poder leer el resto del estado mientras se dibuja
        let hover = a.hover.clone();
        let mut hits = std::mem::take(&mut a.hits);
        hits.clear();
        views::draw(&mut Canvas { dc, fonts: a.fonts, hover: &hover, hits: &mut hits }, a);
        a.hits = hits;
    });
    BitBlt(screen, 0, 0, px(WIDTH), px(HEIGHT), dc, 0, 0, SRCCOPY);
    SelectObject(dc, old_font);
    SelectObject(dc, old);
    DeleteObject(bmp);
    DeleteDC(dc);
    EndPaint(hwnd, &ps);
}

// ---------- Acciones ----------

unsafe fn redraw(hwnd: HWND) {
    InvalidateRect(hwnd, null(), 0);
}

unsafe fn append_chat(who: &str, msg: &str) {
    let log = with(|a| {
        a.chat_empty = false;
        a.log
    }) as HWND;
    let len = GetWindowTextLengthW(log);
    SendMessageW(log, 0x00B1 /* EM_SETSEL */, len as usize, len as isize);
    let sep = if len > 0 { "\r\n\r\n" } else { "" };
    let line = wide(&format!("{sep}{who}: {}", msg.replace('\r', "").replace('\n', "\r\n")));
    SendMessageW(log, 0x00C2 /* EM_REPLACESEL */, 0, line.as_ptr() as isize);
    sync_controls();
}

/// Muestra los cuadros de texto solo en su pantalla (asistente o Programas).
unsafe fn sync_controls() {
    let (log, input, search, page, empty) = with(|a| (a.log, a.input, a.search_box, a.page, a.chat_empty));
    let show = |on: bool| if on { SW_SHOW } else { SW_HIDE };
    ShowWindow(log as HWND, show(page == Page::Assistant && !empty));
    ShowWindow(input as HWND, show(page == Page::Assistant));
    ShowWindow(search as HWND, show(page == Page::Programs));
}

/// Calcula en otro hilo qué ocupa cada cosa dentro de `dir`.
unsafe fn scan_folder(hwnd: HWND, dir: std::path::PathBuf) {
    with(|a| {
        a.folder = dir.clone();
        a.folder_items = None;
        a.scroll = 0;
        a.hover = None;
    });
    background(hwnd, WM_FOLDER_DONE, move || {
        let items = extras::folder_children(&dir);
        (dir, items)
    });
    redraw(hwnd);
}

/// Sube una carpeta; desde la carpeta personal vuelve a Almacenamiento.
unsafe fn folder_up(hwnd: HWND) {
    let (current, home) = with(|a| (a.folder.clone(), extras::home_dir()));
    match current.parent() {
        Some(parent) if Some(&current) != home.as_ref() => scan_folder(hwnd, parent.to_path_buf()),
        _ => go(hwnd, Page::Storage),
    }
}

unsafe fn go(hwnd: HWND, page: Page) {
    // se consulta fuera del cierre: leen el registro y el disco
    let startup = (page == Page::Startup).then(apps::startup_list);
    let autostart = (page == Page::Settings).then(apps::autostart_enabled);
    let has_key = matches!(page, Page::Assistant | Page::Settings).then(|| ai::load_key().is_some());
    let connected = (page == Page::Network).then(net::connected_programs);
    let input = with(|a| {
        a.page = page;
        if let Some(list) = connected {
            a.connected = list;
        }
        a.hover = None;
        a.scroll = 0;
        if let Some(list) = startup {
            a.startup = list;
        }
        if let Some(on) = autostart {
            a.autostart = on;
        }
        if let Some(k) = has_key {
            a.has_key = k;
        }
        a.input
    });
    sync_controls();
    SetFocus(if page == Page::Assistant { input as HWND } else { hwnd });
    match page {
        Page::Storage => scan_storage(hwnd),
        Page::Folders => {
            if let Some(home) = extras::home_dir() {
                scan_folder(hwnd, home);
            }
        }
        _ => {}
    }
    redraw(hwnd);
}

/// Calcula en otro hilo lo que ocupa cada cosa de la sección Almacenamiento.
unsafe fn scan_storage(hwnd: HWND) {
    let Some(admin) = with(|a| (!std::mem::replace(&mut a.scanning, true)).then_some(a.admin)) else { return };
    background(hwnd, WM_STORAGE_DONE, move || extras::storage(admin));
}

unsafe fn perform(hwnd: HWND, action: Action) {
    match action {
        Action::Go(page) => go(hwnd, page),
        Action::Free => free_ram(hwnd),
        Action::Advice => {
            go(hwnd, Page::Assistant);
            ask(hwnd, "Analizá el estado actual de mi PC y dame hasta 3 recomendaciones.".into());
        }
        Action::Ask(question) => ask(hwnd, question.into()),
        Action::Send => send(hwnd),
        Action::Close(name) => close_program(hwnd, name),
        Action::ToggleStartup(i) => toggle_startup(hwnd, i),
        Action::Autostart => toggle_autostart(hwnd),
        Action::Elevate => restart_as_admin(hwnd),
        Action::ShowPrograms(by_cpu) => {
            with(|a| a.by_cpu = by_cpu);
            go(hwnd, Page::Programs);
        }
        Action::Clean(folder) => clean_temp(hwnd, folder),
        Action::EmptyBin => empty_bin(hwnd),
        Action::FolderOpen(i) => {
            let dir = with(|a| {
                let item = a.folder_items.as_ref()?.get(i)?;
                item.dir.then(|| a.folder.join(&item.name))
            });
            if let Some(dir) = dir {
                scan_folder(hwnd, dir);
            }
        }
        Action::FolderUp => folder_up(hwnd),
        Action::Explore => {
            let dir = with(|a| a.folder.clone());
            sys::open(&dir.to_string_lossy());
        }
        Action::Open(target) => sys::open(target),
        Action::OpenDownloads => {
            if let Some(d) = extras::downloads_dir() {
                sys::open(&d.to_string_lossy());
            }
        }
        Action::Quit => {
            DestroyWindow(hwnd);
        }
    }
}

unsafe fn input_text() -> String {
    let input = with(|a| a.input) as HWND;
    let mut buf = [0u16; 2048];
    let n = GetWindowTextW(input, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n.max(0) as usize]).trim().to_string()
}

unsafe fn clear_input() {
    let input = with(|a| a.input) as HWND;
    SetWindowTextW(input, wide("").as_ptr());
    SetFocus(input);
}

unsafe fn ask(hwnd: HWND, question: String) {
    if with(|a| a.ai_busy) {
        return;
    }
    let Some(key) = ai::load_key() else {
        append_chat("Marnitor", "Para usar la IA, pegá tu clave de DeepSeek (empieza con sk-) en el cuadro de abajo y pulsá Enviar. Se guarda cifrada en esta PC.");
        return;
    };
    append_chat("Vos", &question);
    let (system, history) = with(|a| {
        a.ai_busy = true;
        a.say("Consultando a DeepSeek…");
        a.history.push(("user", question));
        // historial corto: menos memoria y menos tokens
        let extra = a.history.len().saturating_sub(7);
        a.history.drain(..extra);
        (a.system_prompt(), a.history.clone())
    });
    redraw(hwnd);
    let target = hwnd as isize;
    std::thread::spawn(move || {
        let result = Box::into_raw(Box::new(ai::chat(&key, &system, &history)));
        if PostMessageW(target as HWND, WM_AI_DONE, 0, result as isize) == 0 {
            drop(Box::from_raw(result));
        }
    });
}

unsafe fn send(hwnd: HWND) {
    let msg = input_text();
    if msg.is_empty() || with(|a| a.ai_busy) {
        return;
    }
    clear_input();
    // una clave pegada se guarda y nunca se muestra ni se envía como mensaje
    if msg.starts_with("sk-") && !msg.contains(' ') {
        let saved = ai::save_key(&msg);
        with(|a| a.has_key |= saved);
        append_chat("Marnitor", if saved { "Clave guardada. Ya podés preguntar." } else { "No pude guardar la clave." });
        return;
    }
    ask(hwnd, msg);
}

unsafe fn free_ram(hwnd: HWND) {
    if with(|a| std::mem::replace(&mut a.freeing, true)) {
        return;
    }
    redraw(hwnd);
    let target = hwnd as isize;
    std::thread::spawn(move || {
        let r = Box::into_raw(Box::new(sys::free_ram()));
        if PostMessageW(target as HWND, WM_FREE_DONE, 0, r as isize) == 0 {
            drop(Box::from_raw(r));
        }
    });
}

/// Vuelve a abrir el programa como administrador y cierra esta copia.
unsafe fn restart_as_admin(hwnd: HWND) {
    let Ok(exe) = std::env::current_exe() else { return };
    let exe = wide(&exe.to_string_lossy());
    // shell32 se carga recién acá: enlazarla de entrada gasta memoria
    let Some(f) = sys::dll_fn("shell32.dll", b"ShellExecuteW\0") else { return };
    type Exec = unsafe extern "system" fn(HWND, *const u16, *const u16, *const u16, *const u16, i32) -> isize;
    let exec: Exec = std::mem::transmute(f);
    let r = exec(hwnd, wide("runas").as_ptr(), exe.as_ptr(), wide("--elevado").as_ptr(), null(), SW_SHOWNORMAL);
    // un valor mayor a 32 indica que arrancó; si no, el usuario canceló
    if r > 32 {
        DestroyWindow(hwnd);
    }
}

/// Ejecuta `f` en otro hilo y entrega el resultado a la ventana como `msg`.
unsafe fn background<T: Send + 'static>(hwnd: HWND, msg: u32, f: impl FnOnce() -> T + Send + 'static) {
    let target = hwnd as isize;
    std::thread::spawn(move || {
        let r = Box::into_raw(Box::new(f()));
        if PostMessageW(target as HWND, msg, 0, r as isize) == 0 {
            drop(Box::from_raw(r));
        }
    });
}

/// Pregunta de sí o no; "No" queda preseleccionado.
unsafe fn confirm(hwnd: HWND, question: &str) -> bool {
    let flags = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2;
    MessageBoxW(hwnd, wide(question).as_ptr(), wide("Marnitor").as_ptr(), flags) == IDYES
}

unsafe fn close_program(hwnd: HWND, name: String) {
    if with(|a| a.closing) {
        return;
    }
    let main = apps::app_of(&name).main;
    let part = if main.eq_ignore_ascii_case(&name) {
        String::new()
    } else {
        format!(" Es parte de {main}, que se cerrará entero.")
    };
    if !confirm(hwnd, &format!("¿Cerrar {name} por completo, también en segundo plano?{part}\n\nGuardá tu trabajo antes de continuar.")) {
        return;
    }
    with(|a| {
        a.closing = true;
        a.say(format!("Cerrando {name}…"));
    });
    redraw(hwnd);
    background(hwnd, WM_CLOSE_DONE, move || {
        let outcome = apps::close(&name);
        (name, outcome)
    });
}
unsafe fn toggle_startup(hwnd: HWND, index: usize) {
    with(|a| {
        let Some(item) = a.startup.get(index) else { return };
        let enable = !item.enabled;
        let ok = apps::set_startup(item, enable);
        let name = item.name.clone();
        a.say(match (ok, enable) {
            (false, _) => format!("No se pudo cambiar {name}."),
            (true, true) => format!("{name} volverá a arrancar con Windows."),
            (true, false) => format!("{name} ya no arrancará con Windows."),
        });
        a.startup = apps::startup_list();
    });
    redraw(hwnd);
}

unsafe fn toggle_autostart(hwnd: HWND) {
    let on = apps::autostart_enabled();
    let msg = match (apps::set_autostart(!on), on) {
        (false, _) => "No se pudo cambiar el arranque.",
        (true, true) => "Marnitor ya no arrancará con Windows.",
        (true, false) => "Marnitor arrancará con Windows.",
    };
    with(|a| {
        a.say(msg);
        a.autostart = apps::autostart_enabled();
    });
    redraw(hwnd);
}

unsafe fn clean_temp(hwnd: HWND, folder: extras::Folder) {
    let Some(dir) = folder.path() else { return };
    if with(|a| std::mem::replace(&mut a.cleaning, true)) {
        return;
    }
    with(|a| a.say("Buscando temporales…"));
    redraw(hwnd);
    background(hwnd, WM_SCAN_DONE, move || {
        let (count, bytes) = extras::clean(&dir, false);
        (dir, count, bytes)
    });
}

unsafe fn empty_bin(hwnd: HWND) {
    let Some((items, bytes)) = extras::recycle_bin().filter(|b| b.0 > 0) else {
        with(|a| a.say("La papelera ya está vacía."));
        redraw(hwnd);
        return;
    };
    if with(|a| a.cleaning) {
        return;
    }
    let question = format!("¿Vaciar la papelera? Se borran {items} elementos ({}) para siempre.", views::size(bytes));
    if !confirm(hwnd, &question) {
        return;
    }
    with(|a| {
        a.cleaning = true;
        a.say("Vaciando la papelera…");
    });
    redraw(hwnd);
    background(hwnd, WM_BIN_DONE, move || (extras::empty_recycle_bin(), bytes));
}

unsafe fn show(hwnd: HWND) {
    with(|a| {
        a.ticks = 0;
        a.refresh(true);
    });
    ShowWindow(hwnd, SW_RESTORE);
    SetForegroundWindow(hwnd);
    redraw(hwnd);
}

unsafe fn tray_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, 1, wide("Abrir Marnitor").as_ptr());
    let auto = apps::autostart_enabled();
    let checked = if auto { MF_CHECKED } else { 0 };
    AppendMenuW(menu, MF_STRING | checked, 3, wide("Arrancar con Windows").as_ptr());
    AppendMenuW(menu, MF_STRING, 2, wide("Salir").as_ptr());
    let mut p: POINT = zeroed();
    GetCursorPos(&mut p);
    // sin esto el menú no se cierra al hacer clic afuera
    SetForegroundWindow(hwnd);
    let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, null());
    DestroyMenu(menu);
    match id {
        1 => show(hwnd),
        3 => toggle_autostart(hwnd),

        2 => {
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

unsafe fn create_controls(hwnd: HWND) {
    let fonts = Fonts::create();
    let edit = |style: u32, (x, y, w, h): Area| {
        let c = CreateWindowExW(
            0, wide("EDIT").as_ptr(), null(), WS_CHILD | style,
            px(x), px(y), px(w), px(h), hwnd, null_mut(), GetModuleHandleW(null()), null(),
        );
        SendMessageW(c, WM_SETFONT, fonts.normal as usize, 0);
        c
    };
    let log = edit(WS_VSCROLL | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32, views::CHAT_LOG);
    let input = edit(ES_AUTOHSCROLL as u32, views::CHAT_INPUT);
    SendMessageW(input, 0x00C5 /* EM_SETLIMITTEXT */, 2000, 0);
    let cue = wide("Escribí tu pregunta…");
    SendMessageW(input, 0x1501 /* EM_SETCUEBANNER */, 1, cue.as_ptr() as isize);
    let search = edit(ES_AUTOHSCROLL as u32, views::SEARCH_INPUT);
    SendMessageW(search, 0x00C5 /* EM_SETLIMITTEXT */, 60, 0);
    let cue = wide("Buscar programa…");
    SendMessageW(search, 0x1501 /* EM_SETCUEBANNER */, 1, cue.as_ptr() as isize);
    // barra de desplazamiento oscura
    if let Some(f) = sys::dll_fn("uxtheme.dll", b"SetWindowTheme\0") {
        let theme: unsafe extern "system" fn(HWND, *const u16, *const u16) -> i32 = std::mem::transmute(f);
        theme(log, wide("DarkMode_Explorer").as_ptr(), null());
    }
    with(|a| {
        a.log = log as isize;
        a.input = input as isize;
        a.search_box = search as isize;
        a.fonts = fonts;
        a.chat_empty = true;
        a.admin = temp::is_admin();
        a.sensor = a.admin.then(temp::CpuSensor::open).flatten();
        a.can_elevate = temp::driver_installed() && !a.admin;
        a.wear = extras::battery_wear().filter(|_| extras::battery().is_some());
        a.refresh(true);
    });
    tray::add(hwnd);
}

/// Zona clicable bajo el cursor.
fn hit(lp: LPARAM) -> Option<Action> {
    let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
    with(|a| {
        a.hits.iter()
            .find(|(r, _)| x >= px(r.0) && x < px(r.0 + r.2) && y >= px(r.1) && y < px(r.1 + r.3))
            .map(|(_, action)| action.clone())
    })
}

unsafe fn set_hover(hwnd: HWND, hover: Option<Action>) {
    let changed = with(|a| {
        let changed = a.hover != hover;
        a.hover = hover;
        changed
    });
    if changed {
        redraw(hwnd);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            create_controls(hwnd);
            SetTimer(hwnd, TIMER, INTERVAL_MS, None);
        }
        WM_TIMER => {
            let visible = IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0;
            let (tip, alert) = with(|a| {
                a.refresh(visible);
                let alert = a.alert();
                if let Some(msg) = &alert {
                    a.say(format!("{msg} Probá \"Recomendaciones IA\"."));
                }
                (a.tooltip(), alert)
            });
            tray::tooltip(hwnd, &tip);
            if let Some(msg) = alert {
                tray::notify(hwnd, "Marnitor", &msg);
            }
            if visible {
                redraw(hwnd);
            }
        }
        // la X deja el programa junto al reloj; se sale desde el menú del icono
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            K32EmptyWorkingSet(GetCurrentProcess());
        }
        WM_SHOWME => show(hwnd),
        // el Explorador se reinició (o recién arranca): hay que volver a poner el icono
        _ if msg == TASKBAR_CREATED.load(Relaxed) => tray::add(hwnd),
        tray::WM_TRAY => match lp as u32 {
            WM_LBUTTONUP => show(hwnd),
            WM_RBUTTONUP => tray_menu(hwnd),
            _ => {}
        },
        WM_SIZE if wp == SIZE_MINIMIZED as usize => {
            K32EmptyWorkingSet(GetCurrentProcess());
        }
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return 1,
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            let dc = wp as HDC;
            SetTextColor(dc, colorref(ui::TEXT));
            SetBkColor(dc, colorref(ui::CARD));
            return EDIT_BRUSH.load(Relaxed);
        }
        WM_LBUTTONUP => {
            if let Some(action) = hit(lp) {
                perform(hwnd, action);
            }
        }
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut track);
            set_hover(hwnd, hit(lp));
        }
        0x02A3 /* WM_MOUSELEAVE */ => set_hover(hwnd, None),
        WM_SETCURSOR if wp == hwnd as usize && with(|a| a.hover.is_some()) => {
            SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            return 1;
        }
        WM_MOUSEWHEEL => {
            let down = ((wp >> 16) as i16) < 0;
            with(|a| {
                let (len, rows) = a.list_size();
                let max = len.saturating_sub(rows);
                a.scroll = if down { (a.scroll + 1).min(max) } else { a.scroll.saturating_sub(1) };
                a.hover = None;
            });
            redraw(hwnd);
        }
        // se escribió en el buscador de Programas
        WM_COMMAND if (wp >> 16) as u32 == EN_CHANGE && lp == with(|a| a.search_box) => {
            let mut buf = [0u16; 64];
            let n = GetWindowTextW(lp as HWND, buf.as_mut_ptr(), buf.len() as i32);
            let text = String::from_utf16_lossy(&buf[..n.max(0) as usize]).trim().to_lowercase();
            with(|a| {
                a.search = text;
                a.scroll = 0;
            });
            redraw(hwnd);
        }
        WM_FOLDER_DONE => {
            let (dir, items) = *Box::from_raw(lp as *mut (std::path::PathBuf, Vec<extras::Entry>));
            // si mientras tanto se entró a otra carpeta, este resultado ya no sirve
            with(|a| {
                if a.folder == dir {
                    a.folder_items = Some(items);
                }
            });
            redraw(hwnd);
        }
        WM_AI_DONE => {
            let result = *Box::from_raw(lp as *mut Result<String, String>);
            let (who, body) = with(|a| {
                a.ai_busy = false;
                a.status.clear();
                match result {
                    Ok(answer) => {
                        a.history.push(("assistant", answer.clone()));
                        ("IA", answer)
                    }
                    Err(e) => {
                        a.history.pop();
                        ("Marnitor", e)
                    }
                }
            });
            append_chat(who, &body);
            redraw(hwnd);
        }
        WM_FREE_DONE => {
            let r = Box::from_raw(lp as *mut sys::FreeResult);
            with(|a| {
                a.freeing = false;
                let cache = if r.standby_purged { " y se vació la caché" } else { "" };
                a.say(format!(
                    "Liberados {:.0} MB ({} procesos recortados{cache}).",
                    r.freed as f64 / 1048576.0,
                    r.processes
                ));
                a.ticks = 0;
                a.refresh(true);
            });
            redraw(hwnd);
        }
        WM_CLOSE_DONE => {
            let (name, outcome) = *Box::from_raw(lp as *mut (String, apps::Outcome));
            let msg = match outcome {
                apps::Outcome::Closed => format!("{name} se cerró."),
                apps::Outcome::Failed(n) => format!("No se pudo cerrar {name}: quedan {n} procesos."),
                apps::Outcome::Waiting => {
                    if confirm(hwnd, &format!("{name} tiene una ventana esperando respuesta.\n\n¿Forzar el cierre? Se pierde lo que no esté guardado.")) {
                        // en otro hilo para no congelar la ventana
                        background(hwnd, WM_CLOSE_DONE, move || {
                            let outcome = apps::force_close(&name);
                            (name, outcome)
                        });
                        return 0;
                    }
                    format!("{name} sigue abierto.")
                }
            };
            with(|a| {
                a.closing = false;
                a.say(msg);
                // actualiza la lista en el momento
                a.ticks = 0;
                a.refresh(true);
            });
            redraw(hwnd);
        }
        WM_SCAN_DONE => {
            let (dir, count, bytes) = *Box::from_raw(lp as *mut (std::path::PathBuf, u32, u64));
            let mb = bytes as f64 / 1048576.0;
            let dir = Some(dir).filter(|_| count > 0);
            let question = |d: &std::path::Path| {
                format!("Se van a borrar {count} archivos temporales ({mb:.0} MB) sin cambios hace más de un día, en:\n{}\n\nNo van a la papelera. Los que estén en uso se saltean. ¿Continuar?", d.display())
            };
            match dir {
                Some(d) if confirm(hwnd, &question(&d)) => {
                    with(|a| a.say("Borrando…"));
                    background(hwnd, WM_CLEAN_DONE, move || extras::clean(&d, true));
                }
                _ => with(|a| {
                    a.cleaning = false;
                    a.say(if count == 0 { "No hay temporales viejos para borrar." } else { "No se borró nada." });
                }),
            }
            redraw(hwnd);
        }
        WM_CLEAN_DONE => {
            let (count, bytes) = *Box::from_raw(lp as *mut (u32, u64));
            with(|a| {
                a.cleaning = false;
                a.say(format!("Borrados {count} archivos ({:.0} MB).", bytes as f64 / 1048576.0));
                a.disk = extras::disk();
            });
            scan_storage(hwnd);
            redraw(hwnd);
        }
        WM_BIN_DONE => {
            let (ok, bytes) = *Box::from_raw(lp as *mut (bool, u64));
            with(|a| {
                a.cleaning = false;
                a.say(if ok { format!("Papelera vacía: {} liberados.", views::size(bytes)) } else { "No se pudo vaciar la papelera.".into() });
                a.disk = extras::disk();
            });
            scan_storage(hwnd);
            redraw(hwnd);
        }
        WM_STORAGE_DONE => {
            let storage = *Box::from_raw(lp as *mut extras::Storage);
            with(|a| {
                a.scanning = false;
                a.storage = Some(storage);
            });
            redraw(hwnd);
        }
        WM_DESTROY => {
            tray::remove(hwnd);
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        DPI.store(GetDpiForSystem() as i32, Relaxed);
        EDIT_BRUSH.store(CreateSolidBrush(colorref(ui::CARD)) as isize, Relaxed);
        ui::init();
        // menús oscuros (función de uxtheme sin nombre público, número 135)
        if let Some(f) = sys::dll_fn("uxtheme.dll", std::slice::from_raw_parts(135 as *const u8, 0)) {
            let dark: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            dark(2);
        }

        let instance = GetModuleHandleW(null());
        let class = wide("Marnitor");
        // si ya está abierto, se muestra esa copia (el mutex vive hasta salir)
        CreateMutexW(null(), 0, wide("Local\\Marnitor").as_ptr());
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        if exists && !std::env::args().any(|a| a == "--elevado") {
            PostMessageW(FindWindowW(class.as_ptr(), null()), WM_SHOWME, 0, 0);
            return;
        }
        let mut wc: WNDCLASSEXW = zeroed();
        wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = instance;
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.hIcon = tray::icon(GetSystemMetrics(SM_CXICON));
        wc.hIconSm = tray::icon(GetSystemMetrics(SM_CXSMICON));
        wc.lpszClassName = class.as_ptr();
        RegisterClassExW(&wc);

        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Relaxed);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let mut r = RECT { left: 0, top: 0, right: px(WIDTH), bottom: px(HEIGHT) };
        AdjustWindowRectExForDpi(&mut r, style, 0, 0, DPI.load(Relaxed) as u32);
        let hwnd = CreateWindowExW(
            0, class.as_ptr(), class.as_ptr(), style,
            CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top,
            null_mut(), null_mut(), instance, null(),
        );
        // barra de título oscura (DWMWA_USE_IMMERSIVE_DARK_MODE)
        let dark: i32 = 1;
        DwmSetWindowAttribute(hwnd, 20, (&dark as *const i32).cast(), 4);
        // color de la barra de título igual al menú lateral (Windows 11)
        let caption = colorref(ui::SIDE);
        DwmSetWindowAttribute(hwnd, 35, (&caption as *const u32).cast(), 4);
        // deja que una copia sin permisos de administrador pida mostrarla
        ChangeWindowMessageFilterEx(hwnd, WM_SHOWME, MSGFLT_ALLOW, null_mut());
        ChangeWindowMessageFilterEx(hwnd, TASKBAR_CREATED.load(Relaxed), MSGFLT_ALLOW, null_mut());
        // al arrancar con Windows queda solo el icono junto al reloj
        if std::env::args().any(|a| a == "--oculto") {
            K32EmptyWorkingSet(GetCurrentProcess());
        } else {
            ShowWindow(hwnd, SW_SHOW);
        }

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN && msg.wParam == VK_RETURN as usize && msg.hwnd as isize == with(|a| a.input) {
                send(hwnd);
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
