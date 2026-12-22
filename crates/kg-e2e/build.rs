//! Типи TL секретних чатів: генератор той самий, що й для API Telegram.

use std::error::Error;
use std::fs::{File, read_to_string};
use std::io::BufWriter;
use std::path::PathBuf;

use grammers_tl_gen::{Config, Outputs, generate_rust_code};
use grammers_tl_parser::errors::ParseError;
use grammers_tl_parser::parse_tl_file;

const SCHEMA: &str = "tl/secret_api.tl";
const LAYER: i32 = 144;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed={SCHEMA}");
    let schema = read_to_string(SCHEMA)?;
    let mut definitions = Vec::new();
    for definition in parse_tl_file(&schema) {
        match definition {
            Ok(definition) => definitions.push(definition),
            // `int ? = Int` та інші вбудовані: вони вже в `grammers-tl-types`.
            Err(ParseError::NotImplemented) => {}
            // Решта — повідомлення, якого потім не зрозумів би застосунок.
            Err(e) => return Err(format!("{SCHEMA}: {e:?}").into()),
        }
    }
    let out = PathBuf::from(std::env::var("OUT_DIR")?);
    let file = |name: &str| File::create(out.join(name)).map(BufWriter::new);
    let mut outputs = Outputs {
        common: file("common.rs")?,
        types: file("types.rs")?,
        functions: file("functions.rs")?,
        enums: file("enums.rs")?,
    };
    let config = Config {
        gen_name_for_id: false,
        deserializable_functions: false,
        // `Debug` показав би текст повідомлення й ключі файлів (інваріант 8).
        impl_debug: false,
        impl_from_enum: false,
        impl_from_type: true,
        impl_serde: false,
    };
    generate_rust_code(&mut outputs, &definitions, LAYER, &config)?;
    outputs.flush()?;
    Ok(())
}
