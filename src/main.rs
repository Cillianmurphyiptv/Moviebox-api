use moviebox_render_api::{api::{router,AppState},providers::moviebox::client::MovieBoxClient};
use std::sync::Arc;
#[tokio::main]
async fn main() -> Result<(),Box<dyn std::error::Error>> {
    let key=std::env::var("MOVIEBOX_API_KEY").map_err(|_|"Set MOVIEBOX_API_KEY to a random secret of at least 32 characters")?;
    if key.len()<32 {return Err("MOVIEBOX_API_KEY must have at least 32 characters".into())}
    let port:u16=std::env::var("PORT").unwrap_or_else(|_|"10000".into()).parse()?;
    let state=AppState{client:MovieBoxClient::new(),key,slots:Arc::new(tokio::sync::Semaphore::new(4))};
    let listener=tokio::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED,port)).await?;
    println!("MovieBox metadata API listening on port {port}; no video proxy enabled");
    axum::serve(listener,router(state)).await?;
    Ok(())
}
