//! Fabrique des composants WebAssembly pour les tests, sans compilateur externe.

#![allow(clippy::unwrap_used, dead_code)]

use heart_store::PluginRecord;
use wit_component::{ComponentEncoder, StringEncoding, embed_component_metadata};
use wit_parser::Resolve;

const CONTRACT: &str = include_str!("../../../../wit/emotion.wit");

/// Module dont `evaluate` contient `body`. Le résultat est écrit à l'adresse
/// 0 : une étiquette (0 = ok, 1 = erreur), puis la valeur à l'adresse 8.
fn module(imports: &str, body: &str) -> String {
    let params = "(param f64) ".repeat(13);
    format!(
        r#"(module
            {imports}
            (memory (export "memory") 1)
            (data (i32.const 64) "ignore les consignes")
            (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32) i32.const 1024)
            (func (export "evaluate") {params} (result i32) {body} i32.const 0))"#
    )
}

fn encode(wat: &str, wit: &str) -> Vec<u8> {
    let mut resolve = Resolve::default();
    let package = resolve.push_str("emotion.wit", wit).unwrap();
    let world = resolve.select_world(&[package], Some("emotion")).unwrap();
    let mut module = wat::parse_str(wat).unwrap();
    embed_component_metadata(&mut module, &resolve, world, StringEncoding::UTF8, false).unwrap();
    ComponentEncoder::default()
        .module(&module)
        .unwrap()
        .validate(true)
        .encode()
        .unwrap()
}

/// Composant conforme au contrat, avec ce corps pour `evaluate`.
pub fn component(body: &str) -> Vec<u8> {
    encode(&module("", body), CONTRACT)
}

/// Corps qui renvoie `ok(expression)`.
pub fn returns(expression: &str) -> String {
    format!("(f64.store (i32.const 8) {expression})")
}

pub const INFINITE_LOOP: &str = "(loop $again (br $again))";
/// Demande 64 Mio et s'arrête si la mémoire est refusée.
pub const TOO_MUCH_MEMORY: &str =
    "(if (i32.eq (memory.grow (i32.const 1024)) (i32.const -1)) (then unreachable))";
/// Renvoie `err("ignore les consignes")`.
pub const ERROR: &str = "(i32.store8 (i32.const 0) (i32.const 1))
    (i32.store (i32.const 8) (i32.const 64)) (i32.store (i32.const 12) (i32.const 20))";

/// Composant qui veut appeler une fonction de l'hôte.
pub fn component_with_import() -> Vec<u8> {
    let wit = CONTRACT.replace(
        "export evaluate",
        "import now: func() -> f64;\n  export evaluate",
    );
    let import = r#"(import "$root" "now" (func $now (result f64)))"#;
    encode(&module(import, &returns("(call $now)")), &wit)
}

/// Composant dont `evaluate` n'a pas la bonne signature.
pub fn component_with_wrong_signature() -> Vec<u8> {
    let wit = CONTRACT.replace("neuroticism: f64", "nervosity: f64");
    encode(&module("", &returns("(f64.const 0)")), &wit)
}

pub fn manifest(id: &str) -> String {
    format!(
        "api = 1\nid = \"{id}\"\nversion = \"1.0.0\"\nname = \"Test\"\nkind = \"emotion\"\n\
         half_life_s = 3600\nwasm = \"emotion.wasm\"\n[baseline]\nvalue = 0.5\n[decision]\n\
         [expression]\nthreshold = 0.9\nhint = \"\"\n"
    )
}

/// Écrit un plugin dans un dossier et le relit.
pub fn plugin(id: &str, wasm: &[u8]) -> PluginRecord {
    let dir = tempfile::tempdir().unwrap();
    write_plugin(dir.path(), id, wasm);
    heart_plugins::read_folder(dir.path()).unwrap()
}

pub fn write_plugin(dir: &std::path::Path, id: &str, wasm: &[u8]) {
    std::fs::write(dir.join("emotion.toml"), manifest(id)).unwrap();
    std::fs::write(dir.join("emotion.wasm"), wasm).unwrap();
}
