//! Offline spike: extract embedded raster and SVG payloads into a sidecar store.
//!
//! This intentionally emits an experimental manifest that the application does
//! not load yet. It is used to measure metadata size and asset deduplication.

use std::{
    collections::HashMap,
    env,
    error::Error,
    fs::{self, File},
    io::{BufReader, BufWriter},
    path::PathBuf,
    time::Instant,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum AssetKind {
    Png,
    Svg,
}

#[derive(Clone, Serialize)]
struct AssetInfo {
    id: u64,
    kind: AssetKind,
    bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    dimensions: Option<[u32; 2]>,
}

#[derive(Default)]
struct Sidecar {
    root: PathBuf,
    pngs: HashMap<String, AssetInfo>,
    svgs: HashMap<String, AssetInfo>,
    entries: Vec<AssetInfo>,
    occurrences: usize,
    encoded_png_bytes: u64,
    svg_bytes: u64,
}

impl Sidecar {
    fn new(root: PathBuf) -> Result<Self, Box<dyn Error>> {
        if root.exists() {
            return Err(format!("La destination existe déjà : {}", root.display()).into());
        }
        fs::create_dir_all(root.join("assets"))?;
        Ok(Self {
            root,
            ..Self::default()
        })
    }

    fn add_png(&mut self, encoded: &str) -> Result<AssetInfo, Box<dyn Error>> {
        self.occurrences += 1;
        self.encoded_png_bytes += encoded.len() as u64;
        if let Some(info) = self.pngs.get(encoded) {
            return Ok(info.clone());
        }

        let bytes = STANDARD.decode(encoded)?;
        let dimensions = png_dimensions(&bytes).ok_or_else(|| {
            format!(
                "En-tête PNG invalide pour l’image {}",
                self.entries.len() + 1
            )
        })?;
        let info = AssetInfo {
            id: self.entries.len() as u64 + 1,
            kind: AssetKind::Png,
            bytes: bytes.len() as u64,
            dimensions: Some(dimensions),
        };
        fs::write(self.asset_path(info.id, info.kind), &bytes)?;
        self.pngs.insert(encoded.to_owned(), info.clone());
        self.entries.push(info.clone());
        Ok(info)
    }

    fn add_svg(&mut self, source: &str) -> Result<AssetInfo, Box<dyn Error>> {
        self.occurrences += 1;
        self.svg_bytes += source.len() as u64;
        if let Some(info) = self.svgs.get(source) {
            return Ok(info.clone());
        }

        let info = AssetInfo {
            id: self.entries.len() as u64 + 1,
            kind: AssetKind::Svg,
            bytes: source.len() as u64,
            dimensions: None,
        };
        fs::write(self.asset_path(info.id, info.kind), source.as_bytes())?;
        self.svgs.insert(source.to_owned(), info.clone());
        self.entries.push(info.clone());
        Ok(info)
    }

    fn asset_path(&self, id: u64, kind: AssetKind) -> PathBuf {
        let extension = match kind {
            AssetKind::Png => "png",
            AssetKind::Svg => "svg",
        };
        self.root
            .join("assets")
            .join(format!("{id:08}.{extension}"))
    }

    fn rewrite(&mut self, value: &mut Value) -> Result<(), Box<dyn Error>> {
        match value {
            Value::Array(values) => {
                for value in values {
                    self.rewrite(value)?;
                }
            }
            Value::Object(object) => {
                if let Some(Value::String(encoded)) = object.get_mut("raster") {
                    let encoded = std::mem::take(encoded);
                    let asset = self.add_png(&encoded)?;
                    object.insert(
                        "raster".into(),
                        json!({
                            "asset": asset.id,
                            "width": asset.dimensions.unwrap()[0],
                            "height": asset.dimensions.unwrap()[1],
                        }),
                    );
                }
                if let Some(Value::String(source)) = object.get_mut("svg") {
                    let source = std::mem::take(source);
                    let asset = self.add_svg(&source)?;
                    object.insert("svg".into(), json!({ "asset": asset.id }));
                }
                for (key, value) in object.iter_mut() {
                    if key != "raster" && key != "svg" {
                        self.rewrite(value)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn write_index(&self) -> Result<(), Box<dyn Error>> {
        let index = File::create(self.root.join("asset-index.json"))?;
        serde_json::to_writer(BufWriter::new(index), &self.entries)?;
        Ok(())
    }
}

fn png_dimensions(bytes: &[u8]) -> Option<[u32; 2]> {
    (bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR")
        .then(|| {
            [
                u32::from_be_bytes(bytes[16..20].try_into().unwrap()),
                u32::from_be_bytes(bytes[20..24].try_into().unwrap()),
            ]
        })
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let input = PathBuf::from(
        args.next()
            .ok_or("usage: asset_sidecar_poc <file> <output-dir>")?,
    );
    let output = PathBuf::from(
        args.next()
            .ok_or("usage: asset_sidecar_poc <file> <output-dir>")?,
    );
    let input_bytes = fs::metadata(&input)?.len();
    let parse_started = Instant::now();
    let mut manifest: Value = serde_json::from_reader(BufReader::new(File::open(&input)?))?;
    let parse_time = parse_started.elapsed();

    let mut sidecar = Sidecar::new(output.clone())?;
    let extraction_started = Instant::now();
    sidecar.rewrite(&mut manifest)?;
    sidecar.write_index()?;
    let extraction_time = extraction_started.elapsed();

    let manifest_file = File::create(output.join("manifest.json"))?;
    serde_json::to_writer(BufWriter::new(manifest_file), &manifest)?;
    let manifest_bytes = fs::metadata(output.join("manifest.json"))?.len();
    let asset_bytes: u64 = sidecar.entries.iter().map(|asset| asset.bytes).sum();
    println!("Entrée : {} Mo", input_bytes / 1_000_000);
    println!("JSON vers Value : {:.3}s", parse_time.as_secs_f64());
    println!(
        "Extraction et déduplication : {:.3}s",
        extraction_time.as_secs_f64()
    );
    println!("Occurrences raster/SVG : {}", sidecar.occurrences);
    println!(
        "Base64 PNG retiré du manifeste : {:.1} Mo",
        sidecar.encoded_png_bytes as f64 / 1_000_000.0
    );
    println!(
        "SVG retiré du manifeste : {:.1} Mo",
        sidecar.svg_bytes as f64 / 1_000_000.0
    );
    println!(
        "Assets uniques : {} ({} Mo)",
        sidecar.entries.len(),
        asset_bytes / 1_000_000
    );
    println!("Manifeste prototype : {} Mo", manifest_bytes / 1_000_000);
    println!("Sortie : {}", output.display());
    Ok(())
}
