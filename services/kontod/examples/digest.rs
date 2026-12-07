//! The `bill@1` digest of a sealed bill: `cargo run -p kontod --example digest -- <zone>`
//! reads konto's bill as JSON on stdin and prints `sha256:…`. The site's demo bill uses it.

use std::io::Read as _;

#[expect(
    clippy::disallowed_methods,
    reason = "a command-line tool reads its argument"
)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let zone = std::env::args()
        .nth(1)
        .ok_or("the zone, such as Europe/Berlin, is missing")?;
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text)?;
    let bill: konto_bill::Bill = serde_json::from_str(&text)?;
    let context = kontod::profiles::Context {
        zone,
        ..kontod::profiles::Context::default()
    };
    let document = kontod::profiles::document(&bill, &context)?;
    println!("{}", kontod::profiles::digest(&document)?);
    Ok(())
}
