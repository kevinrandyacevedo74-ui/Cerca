use std::env;
#[tokio::main]
async fn main() {
    let file = env::var("CERCA_DATABASE").unwrap_or_else(|_| "cerca.sqlite".into());
    let conn = rusqlite::Connection::open(file).expect("Abrir base de datos");
    let app = cerca_server::app(conn).expect("Inicializar datos");
    let host = env::var("CERCA_BIND").unwrap_or_else(|_| "127.0.0.1".into());
    let port = env::var("PORT").unwrap_or_else(|_| "8080".into());
    let listener = tokio::net::TcpListener::bind(format!("{host}:{port}"))
        .await
        .unwrap();
    axum::serve(listener, app).await.unwrap()
}
