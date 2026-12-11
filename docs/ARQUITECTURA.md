# Arquitectura de Marnitor

Prioridad del proyecto: **gastar la menor RAM posible**. De ahí salen casi todas las decisiones.

## Archivos

| Archivo | Contenido |
|---|---|
| `src/main.rs` | Estado (`App`), ventana, mensajes de Windows, acciones, avisos, texto de contexto para la IA |
| `src/views.rs` | Las pantallas; solo dibujan a partir del estado |
| `src/ui.rs` | Colores, escala DPI, primitivas de dibujo, zonas clicables |
| `src/sys.rs` | CPU, RAM, procesos (memoria y CPU por programa), GPU, liberación de memoria |
| `src/temp.rs` | Temperatura de CPU Intel mediante PawnIO |
| `src/apps.rs` | Cierre de programas y programas de inicio |
| `src/extras.rs` | Batería, discos, papelera, tamaño de carpetas, limpieza de temporales |
| `src/net.rs` | Velocidad de red y programas conectados |
| `src/ai.rs` | Cliente de DeepSeek y guardado de la clave |
| `src/tray.rs` | Icono junto al reloj y notificaciones |
| `build.rs` | Incrusta icono y manifiesto en el `.exe` |
| `assets/hacer_icono.ps1` | Genera `marnitor.ico` |

## Funcionamiento

### Ciclo principal

Un temporizador cada 2 segundos llama a `App::refresh`, evalúa los avisos y actualiza el texto del icono. Solo se redibuja si la ventana está visible.

| Dato | Frecuencia |
|---|---|
| CPU, temperatura, RAM, batería | cada 2 s |
| Programas y disco | cada 10 s, con la ventana visible; programas cada 2 s en su pantalla |
| Velocidad de red | cada 2 s, con la ventana visible |
| Programas conectados | cada 2 s, solo en la pantalla Red |
| Carpetas grandes | al entrar a cada carpeta, en otro hilo |
| Almacenamiento (temporales, papelera, Descargas) | al entrar a esa pantalla y después de limpiar, en otro hilo |
| GPU | al arrancar o mostrar la ventana; cada 2 s solo si tiene sensor y está visible |
| Desgaste de batería | una vez, al arrancar |

Al ocultar o minimizar la ventana se recorta la memoria propia (`K32EmptyWorkingSet`).

### Hilos

La interfaz es un solo hilo con el estado en un `thread_local`. Lo lento (IA, liberar RAM, cerrar programas, temporales) corre en un hilo aparte y devuelve el resultado con un mensaje `WM_APP + n`.

Dentro del cierre de `with(...)` **no** hay que llamar a funciones de Win32 que envíen mensajes: volverían a pedir el estado prestado y el programa se caería.

### Interfaz

Formas con GDI+, texto con GDI, doble búfer. Cada pantalla registra sus zonas clicables (`Area`, `Action`) al dibujarse, y el clic busca en esa lista. Los únicos controles nativos son los dos cuadros de texto del asistente. Tamaño fijo de 900×600 lógicos, escalado según el DPI del sistema.

### Una sola copia

Un mutex `Local\Marnitor` detecta si ya está abierto; la segunda copia envía `WM_SHOWME` y termina. La copia reiniciada como administrador usa `--elevado` para saltarse esa comprobación.

## Detalles por función

- **CPU:** diferencia de `GetSystemTimes` entre dos muestras.
- **CPU por programa:** diferencia de `GetProcessTimes` por proceso (`sys::ProcMeter`), dividida por el tiempo transcurrido y la cantidad de núcleos. Si la muestra anterior tiene más de 12 s (ventana recién mostrada), no se muestra y se vuelve a medir en el siguiente ciclo.
- **Red:** `GetIfTable2` (solo placas físicas conectadas, sin filtros ni loopback) y `GetExtendedTcpTable` para las conexiones establecidas por proceso. `iphlpapi.dll` se carga al usarla.
- **Carpetas grandes:** recorre la carpeta sin seguir enlaces; no cuenta los archivos solo en la nube (atributos `OFFLINE` o `RECALL_ON_DATA_ACCESS`). El resultado llega con la ruta y se descarta si mientras tanto se entró a otra carpeta.
- **Papelera:** `SHQueryRecycleBinW` y `SHEmptyRecycleBinW` de shell32 (ya enlazada por el icono).
- **GPU:** funciones `D3DKMT*` de `gdi32.dll`.
- **Temperatura:** carga `PawnIOLib.dll` por ruta completa desde `Program Files` y lee los MSR `0x1A2` (temperatura máxima) y `0x1B1` (grados que faltan para llegar a ella).
- **Desgaste:** `IOCTL_BATTERY_QUERY_INFORMATION` sobre la primera batería.
- **Cerrar programas:** sube por el árbol de procesos mientras el padre esté en la misma carpeta o una superior; no cruza hacia Steam desde los juegos en `steamapps`.
- **Inicio:** lee las claves `Run` y las carpetas de inicio; escribe solo en `StartupApproved`.
- **IA:** WinHTTP (TLS de Windows), modelo `deepseek-flash`, sin razonamiento, máximo 700 tokens, historial de hasta 7 mensajes.

## Para mantenerlo liviano

- No agregar dependencias pesadas.
- Cargar las DLL poco usadas al momento de usarlas (`sys::dll_fn`).
- El perfil `release` optimiza tamaño (`opt-level = "z"`, LTO, `panic = "abort"`, `strip`).

`build.rs` arma a mano el objeto COFF de recursos porque la toolchain GNU no trae compilador de recursos. Está escrito para x86-64.
