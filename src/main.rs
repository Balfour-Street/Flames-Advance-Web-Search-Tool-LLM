mod api;
mod console;
mod extract;
mod index;
mod mcp;
mod regions;
mod research;
mod safety;
mod sessions;
mod store;
mod tor;
mod web;
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    api::launch().await
}
