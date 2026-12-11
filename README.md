<p align="center">
  <img src="assets/marnitor.png" width="96" alt="Icono de Marnitor">
</p>

<h1 align="center">Marnitor</h1>

<p align="center">
  Monitor del sistema para Windows, liviano y en español, con asistente de IA.<br>
  Escrito en Rust directamente sobre Win32: sin Electron, sin .NET, sin frameworks de interfaz.
</p>

## Qué hace

| Sección | Para qué sirve |
|---|---|
| **Resumen** | Uso de CPU y RAM, temperatura, historial de 2 minutos, batería (con desgaste), disco, botones **Liberar RAM** y **Pedir consejos** |
| **Programas** | Los 10 que más memoria usan, con botón para cerrarlos |
| **Inicio** | Activar o desactivar lo que arranca con Windows |
| **Asistente IA** | Preguntas a DeepSeek sobre el estado actual del equipo |
| **Ajustes** | Arranque con Windows, temperatura, limpieza de temporales, clave de la IA y salida |

Además queda como icono junto al reloj, con CPU, temperatura y RAM al pasar el mouse.

### Consumo

- Ejecutable de unos **450 KB**, sin instalador.
- En una medición con la app en uso como administrador: **3 MB** de RAM física (*working set*) y **9 MB** de memoria privada. Varía según el equipo.
- Con la ventana oculta mide solo lo necesario para el icono y los avisos.

## Requisitos

- Windows 10 u 11 de 64 bits.
- Opcional, para la **temperatura de CPU**: procesador Intel, [PawnIO](https://pawnio.eu) instalado y ejecutar Marnitor como administrador.
- Opcional, para el **asistente**: una clave API de [DeepSeek](https://platform.deepseek.com) con saldo e internet.

## Instalación

Por ahora se compila desde el código (ver [Compilar](#compilar)). Después:

1. Copiá `target\release\marnitor.exe` a una carpeta fija, por ejemplo `%LOCALAPPDATA%\Programs\Marnitor\`.
2. Abrilo.
3. Si querés que arranque solo, activá **Ajustes → Arrancar con Windows**. Se guarda la ruta actual del `.exe`, así que activalo después de moverlo.

Opciones de línea de comandos: `--oculto` arranca sin ventana, solo con el icono.

## Uso

La **X** oculta la ventana, no cierra el programa. Para salir: **Ajustes → Salir**, o clic derecho en el icono → **Salir**. Abrir el `.exe` otra vez muestra la copia que ya está funcionando.

### Temperatura

Marnitor lee el sensor del propio procesador a través del driver PawnIO. Sin permisos de administrador aparece el botón **Ver temperatura**, que reinicia la app con esos permisos.

> El arranque automático con Windows es **sin** permisos de administrador: después de encender hay que pulsar **Ver temperatura** para tenerla (y para recibir el aviso de calor).

La temperatura de GPU se muestra solo si el driver de video publica un sensor; los gráficos integrados normalmente no lo hacen. Esta lectura todavía **no está probada** en un equipo con GPU que tenga sensor.

### Avisos

Notificaciones de Windows, como máximo una cada 10 minutos por tipo:

| Aviso | Condición |
|---|---|
| CPU caliente | 90 °C o más durante unos 10 segundos |
| Memoria llena | RAM al 90 % o más |
| Batería baja | 15 % o menos, sin enchufar |

### Liberar RAM

Pide a Windows que recorte la memoria de los procesos accesibles. Como administrador, además vacía la caché en espera. El efecto es temporal: los programas vuelven a ocupar memoria a medida que la necesitan.

### Cerrar programas

- Pide confirmación y primero intenta un cierre normal, como pulsar la X.
- Si queda una ventana esperando respuesta (por ejemplo "¿guardar cambios?"), pregunta antes de forzar.
- Cierra la aplicación entera: si un proceso auxiliar pertenece a otro programa (como los de Steam), cierra también el principal para que no lo reabra.
- No ofrece cerrar componentes de Windows, procesos de otras sesiones ni a sí mismo.

### Programas de inicio

Usa el mismo interruptor que el Administrador de tareas: **no borra nada** y todo se puede reactivar. Las entradas para todos los usuarios requieren administrador.

### Limpiar temporales

Borra de `%LOCALAPPDATA%\Temp` los archivos creados y modificados hace más de 24 horas. Muestra cuántos son y pide confirmación. **No van a la papelera.** No sigue enlaces ni accesos a otras carpetas.

### Asistente IA

La primera vez, pegá tu clave (`sk-…`) en el cuadro y pulsá **Enviar**. También se puede definir la variable de entorno `DEEPSEEK_API_KEY`. El uso de la API lo cobra DeepSeek.

## Privacidad

Marnitor solo se conecta a internet cuando usás el asistente, y solo a `api.deepseek.com` por HTTPS. En cada pregunta envía:

- tu pregunta y los últimos mensajes de la conversación;
- uso de CPU y RAM, temperatura, nombre de la GPU, espacio en disco y batería;
- los nombres y la memoria de los 5 programas que más consumen.

La clave se guarda en `%APPDATA%\Marnitor\key.bin`, cifrada con DPAPI para tu usuario de Windows.

## Compilar

Con [Rust](https://rustup.rs) y la toolchain GNU (no hace falta Visual Studio):

```powershell
rustup default stable-x86_64-pc-windows-gnu
cargo build --release
```

El resultado queda en `target\release\marnitor.exe`. La toolchain MSVC no está probada.

### Pruebas

```powershell
cargo test --release
```

> Las pruebas tocan el sistema real: abren y cierran procesos de prueba propios, crean y borran archivos en la carpeta temporal y escriben una entrada de inicio inventada en el registro, que luego eliminan.

Hay diagnósticos manuales marcados como `ignored` (sensor, batería, lista de inicio, árbol de Steam):

```powershell
cargo test --release -- --ignored --nocapture
```

El del sensor necesita administrador y carga la CPU durante 8 segundos.

## Desinstalar

1. Desactivá **Arrancar con Windows** y salí de la app.
2. Borrá el `.exe` y la carpeta `%APPDATA%\Marnitor`.

## Documentación técnica

La estructura del código y las decisiones de diseño están en [docs/ARQUITECTURA.md](docs/ARQUITECTURA.md).

## Componentes de terceros

`assets/IntelMSR.bin` es un módulo de [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) 0.2.12, bajo licencia **LGPL-2.1-or-later** (texto en [assets/COPYING](assets/COPYING)). Va incrustado en el ejecutable. El driver PawnIO se instala por separado.

Dependencias de Rust: [`windows-sys`](https://crates.io/crates/windows-sys) y [`serde_json`](https://crates.io/crates/serde_json).

Todos los avisos están en [TERCEROS.md](TERCEROS.md). El fuente del módulo está en [assets/IntelMSR-fuente](assets/IntelMSR-fuente).

Al repartir el ejecutable, acompañalo con `LICENSE`, `TERCEROS.md` y `assets/COPYING`.

## Licencia

[MIT](LICENSE) © 2026 Marco Ibarra. Los componentes de terceros conservan sus propias licencias.
