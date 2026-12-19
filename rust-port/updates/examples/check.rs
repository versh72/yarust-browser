fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let version = std::env::args()
        .nth(1)
        .ok_or("pass installed version x.y.z")?;
    match yarust_update::check(&version)? {
        Some(offer) => println!("Available: {}", offer.version()),
        None => println!("No newer stable release."),
    }
    Ok(())
}
