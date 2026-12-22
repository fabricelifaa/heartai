//! Convertit un module `wasm32-unknown-unknown` en composant, comme
//! `wasm-tools component new`, sans outil à installer.
//!
//! `cargo run -p heart-plugins --example componentize -- module.wasm emotion.wasm`

use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output] = args.as_slice() else {
        return Err("usage : componentize MODULE.wasm COMPOSANT.wasm".into());
    };
    let component = wit_component::ComponentEncoder::default()
        .module(&std::fs::read(input)?)?
        .validate(true)
        .encode()?;
    std::fs::write(output, component)?;
    Ok(())
}
