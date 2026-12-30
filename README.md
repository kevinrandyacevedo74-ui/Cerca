# Cerca

Comparte archivos entre Windows y tus teléfonos o tabletas Huawei. Inicia sesión con la misma cuenta de Cerca en cada equipo. Puedes enviar directamente por la red local o dejar un archivo cifrado en el buzón de otro equipo, incluso si está apagado.

**[Descargas para Windows y Android](https://github.com/kevinrandyacevedo74-ui/Cerca/releases)**

| Dispositivo | Archivo | Requisitos |
| --- | --- | --- |
| PC | `Cerca-Windows-x64.exe` | Windows 10 u 11 de 64 bits, Intel o AMD |
| Teléfono o tableta | `Cerca-Android-arm64.apk` | ARM64, Android 10 o posterior (API 29+), OpenGL ES 3 y soporte de APK |

Se admiten dispositivos con EMUI y versiones de HarmonyOS compatibles con esas API de Android. HarmonyOS NEXT sin compatibilidad APK queda fuera. Cerca usa un protocolo propio y no necesita servicios de Google. Está en pruebas. Falta verificar el conjunto en hardware Huawei y Windows.

## Vincular los equipos

1. Actualiza **ambos** equipos a la versión 0.2.0. Las conexiones con la versión anterior son incompatibles. El ejecutable de Windows es portátil y no lleva firma de editor. El APK mantiene el identificador y la firma de la primera versión.
2. Con Internet, abre Cerca en el primer equipo y pulsa **Crear cuenta**. Usa un nombre de 3 a 40 caracteres (letras a-z, números, punto, guion y guion bajo) y una contraseña única de 10 caracteres o más. Asigna un nombre identificable al equipo, como «PC de casa».
3. Guarda la contraseña en un gestor. No hay restablecimiento ni recuperación de archivos si la olvidas. Para poder escribirla también en la pantalla táctil, usa caracteres presentes en el teclado de Cerca.
4. En cada equipo adicional pulsa **Iniciar sesión** con las mismas credenciales y otro nombre de equipo. Las sesiones se conservan al reiniciar. No tienes que emparejar con códigos ni introducir una IP.
5. La lista se actualiza cada 12 segundos con la app en reposo. También puedes pulsar **Actualizar dispositivos y buzón**.

## Enviar y recibir

Pulsa **Elegir archivo** o arrastra un archivo a la ventana del PC. Elige un dispositivo vinculado y confirma el método de envío.

- **Enviar por Internet** funciona entre redes diferentes. El receptor puede estar desconectado. Cuando abra Cerca, verá el archivo en **Recibidos**. Al pulsar **Descargar** se verifica, se guarda y se solicita al servidor que borre la copia. **Descartar** la elimina sin guardarla. El aviso de envío confirma la subida al buzón, no la descarga por el destinatario.
- **Enviar por red local** aparece si se detecta el otro equipo en la misma red privada. Funciona sin Internet después de iniciar sesión y sincronizar los dispositivos en ambos extremos. Mantén ambas aplicaciones abiertas y acepta la solicitud en el destino antes de 90 segundos. En Windows permite Cerca en redes privadas. Se usan UDP y TCP en el puerto 42836. Las redes de invitados pueden impedir la detección.
- En Windows, busca los archivos en **Descargas/Cerca**. En Android, en **Descargas**. Mantén la aplicación en primer plano durante cada subida o descarga. Android puede requerir espacio para una copia temporal.

### Límites de la versión de prueba

El buzón admite hasta **100 MiB por archivo**, 20 envíos y 200 MiB en total por cuenta, sujetos al espacio compartido disponible. Las copias caducan a las **24 horas** desde el inicio del envío. Los envíos incompletos caducan a la hora. La limpieza se ejecuta cada cinco minutos. Para archivos mayores usa la red local. Se transfiere un archivo a la vez.

En **Mis dispositivos** puedes desvincular un equipo o cerrar la sesión actual. Esto requiere Internet, invalida el acceso al servidor y elimina los envíos pendientes relacionados con ese equipo. Los demás equipos actualizan la lista en su próxima sincronización. Las copias descargadas permanecen en disco. Un dispositivo sin conexión conserva su información local hasta sincronizar.

## Privacidad y disponibilidad

El cliente deriva secretos separados de autenticación y cifrado con Argon2id y HKDF. La contraseña y la clave de archivos permanecen en los clientes. El servidor guarda un verificador Argon2id y los resúmenes de los tokens de sesión. Los nombres y contenidos de los archivos viajan cifrados con XChaCha20-Poly1305 en bloques de 1 MiB a través de HTTPS. El servidor conoce el nombre de usuario, nombres e identificadores de equipos, actividad, tamaños y destinatarios. En la red local se anuncia un identificador de dispositivo y se usa Noise con una clave derivada para la pareja de equipos. El protocolo no cuenta con auditoría independiente.

Windows protege la sesión con DPAPI y Android usa almacenamiento privado con copia de seguridad desactivada. Trata todos los equipos de tu cuenta como equipos de confianza. Las credenciales son propias de Cerca y no deben coincidir con las de Google o GitHub.

El servidor de esta versión está alojado en Railway. Su continuidad depende de los recursos y del saldo del proyecto. El buzón es temporal. Conserva tus originales hasta confirmar la recepción.

## Desarrollo

La interfaz, el transporte, el servidor y el empaquetador están escritos en Rust. Se usan egui/eframe, axum y SQLite. Android también necesita XML para el manifiesto y los recursos. La dependencia `robius-file-picker` incluye un puente Java para el selector del sistema y MediaStore. El adaptador de `android/activity` proporciona la actividad Android actual.

Con Rust estable reciente y las herramientas de compilación de tu sistema puedes ejecutar lo siguiente.

```sh
cargo test --locked --workspace
cargo run --locked --release --bin cerca
cargo run --locked --release -p cerca-server
```

El servidor local escucha en 127.0.0.1 y usa `cerca.sqlite`. Configura `CERCA_BIND`, `PORT` y `CERCA_DATABASE` para otras instalaciones. Para producción, usa una única instancia con disco persistente en `/data`, terminación HTTPS y comprobación de salud en `/health`. Se incluyen Dockerfile y railway.toml. El cliente compilado usa la URL HTTPS de `DEFAULT_SERVER` en `core/src/cloud.rs`. Cambiar de servidor requiere recompilar y volver a vincular. No subas claves, bases de datos ni sesiones al repositorio.

La prueba de integración local lanza un servidor aislado y comprueba registro, autenticación, aislamiento entre cuentas, transferencia, eliminación y revocación. La prueba opcional `hosted_mailbox` utiliza el servidor real con una cuenta sintética, borra el envío y revoca ambas sesiones.

### Compilar para Windows

En Windows x64, con Rust y Visual Studio Build Tools para C++ instalados, ejecuta `cargo build --locked --release --bin cerca`. El archivo resultante es `target/release/cerca.exe`.

### Compilar el APK en Linux x86-64

Usa JDK 21, zip, Android SDK Platform 35, Build Tools 35.0.0 y NDK r27c. Define `ANDROID_HOME` y `ANDROID_NDK_HOME` con las rutas absolutas del SDK y del NDK. Para una instalación propia necesitas una clave de firma. Conserva la clave y la contraseña fuera del repositorio. Android requiere la misma clave para actualizar una instalación.

```bash
rustup target add aarch64-linux-android
export CERCA_KEYSTORE="$HOME/cerca.p12"
# Solo la primera vez, si aún no tienes una clave
keytool -genkeypair -keystore "$CERCA_KEYSTORE" -alias cerca -keyalg RSA -keysize 3072 -validity 10000
read -rs -p 'Contraseña de firma ' CERCA_KEY_PASS
export CERCA_KEY_PASS
mkdir -p target
rustc --edition 2021 android/apk.rs -o target/apk
target/apk
unset CERCA_KEY_PASS
```

El empaquetador genera y verifica `target/apk-out/Cerca-Android-arm64.apk`. La compilación propia utiliza tu firma y no podrá actualizar directamente un APK firmado con otra clave.
