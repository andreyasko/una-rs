//! The site's server: `serve`, `worker`, `migrate`, `openapi` and `admin`
//! from una-rs, over the site's modules.

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    una_server::main(una_server::Site::new(site::modules())).await
}
