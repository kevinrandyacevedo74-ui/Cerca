# Cerca

Envía archivos entre un PC y un teléfono o tableta Huawei por la red local. Puedes enviar en ambos sentidos. Funciona sin cuenta, conexión a internet ni servicios de Google.

**[Descargar desde GitHub Releases](https://github.com/kevinrandyacevedo74-ui/Cerca/releases)**

| Dispositivo | Archivo | Requisitos |
| --- | --- | --- |
| PC | `Cerca-Windows-x64.exe` | Windows 10 u 11 de 64 bits, procesador Intel o AMD |
| Teléfono o tableta | `Cerca-Android-arm64.apk` | ARM64, Android 10 o posterior (API 29+), OpenGL ES 3 y soporte de APK |

En Huawei importa la compatibilidad del dispositivo con las API de Android. EMUI y algunas versiones de HarmonyOS admiten APK. HarmonyOS NEXT sin esa compatibilidad queda fuera de esta versión. La primera versión es experimental y aún requiere pruebas en dispositivos físicos.

## Primer envío

1. Abre el ejecutable portátil en el PC. Si Windows pregunta por el acceso de red, permítelo solo en una red privada de confianza. El ejecutable no tiene firma de editor de Windows.
2. Descarga e instala el APK en el Huawei desde la publicación de este repositorio. Si tu sistema requiere autorización para instalar desde el navegador o el gestor de archivos, puedes retirarla después de la instalación.
3. Conecta ambos equipos a la misma Wi‑Fi. Abre Cerca en los dos y mantén las pantallas activas hasta que termine el envío.
4. En el origen, pulsa **Elegir archivo**. En el PC también puedes arrastrar un archivo a la ventana. Elige el equipo de destino por su nombre e IP.
5. Introduce en el origen las seis cifras que muestra el destinatario en **Para recibir**. Pulsa **Solicitar envío**.
6. En el destino, comprueba el nombre y el tamaño y pulsa **Aceptar y guardar**. Tienes 90 segundos. Espera el mensaje de confirmación.

Los archivos recibidos se guardan en **Descargas/Cerca** en Windows y en **Descargas** en Android. Windows numera los duplicados. En Android el sistema administra los nombres. El teléfono puede necesitar espacio adicional para una copia temporal del archivo.

## Si los equipos no aparecen

- Pulsa **Conectar por IP** después de elegir el archivo e introduce la IPv4 privada del receptor. Si hay varias, prueba la de la red Wi‑Fi compartida. El PIN cambia después de cada intento de conexión entrante.
- Algunas redes para invitados impiden la comunicación entre equipos, incluso por IP. Usa una red privada que permita conexiones entre clientes. Las VPN y los adaptadores virtuales pueden cambiar las rutas.
- Cerca usa el puerto **42836 UDP** para descubrir equipos y **42836 TCP** para enviar. Revisa el permiso de la aplicación en el firewall de la red privada. No abras puertos en el router.
- En Huawei, mantén Cerca en primer plano durante el envío. Si se interrumpe, vuelve a intentarlo con el PIN actual.

## Alcance y privacidad

Cerca se instala en ambos extremos y usa su propio protocolo. Esta versión envía un archivo cada vez. No se conecta a Quick Share, Huawei Share ni Bluetooth y no crea una red Wi‑Fi Direct. La selección se hace dentro de la aplicación.

Durante la búsqueda se anuncian por UDP un identificador temporal y el tipo de equipo. Los dispositivos de la red pueden ver la IP y esos anuncios. El PIN se verifica mediante SPAKE2 y la clave resultante se utiliza con Noise NNpsk0, X25519 y ChaCha20-Poly1305. Los metadatos y el contenido viajan cifrados por TCP. El receptor valida el tamaño y el SHA-256 antes de guardar y confirma el resultado al emisor. Usa una red de confianza, protege el PIN y rechaza las solicitudes inesperadas. El protocolo aún no cuenta con una auditoría de seguridad independiente.

## Desarrollo

El código de la aplicación, la interfaz egui/eframe, el transporte y el empaquetador están escritos en Rust. El proyecto Android incluye un manifiesto y recursos XML. La dependencia `robius-file-picker` usa internamente un puente Java para el selector de documentos y MediaStore. El adaptador local de Rust en `android/activity` le proporciona la actividad real de Android. No se requiere Google Play Services.

Instala Rust estable reciente mediante rustup. Desde la raíz del proyecto ejecuta lo siguiente para probar y abrir la aplicación de escritorio.

```sh
cargo test --locked --workspace
cargo run --locked --release --bin cerca
```

La prueba opcional de integración requiere una interfaz IPv4 privada y los puertos de Cerca libres. Inicia el servicio real y transfiere un archivo de prueba en la misma máquina.

```sh
cargo test --locked -p cerca local_service_receives_and_changes_pin -- --ignored
```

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
