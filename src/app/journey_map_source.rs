use std::{
    cmp::Reverse,
    fs,
    io::{self, Cursor},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

use image::{ImageDecoder, codecs::png::PngDecoder};

use crate::board::items::RasterImage;

pub(super) const REGION_SIDE: u32 = 512;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Layer {
    Day,
    Topographic,
    Night,
    Cave(u32),
}

impl Layer {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "day" => Self::Day,
            "topo" => Self::Topographic,
            "night" => Self::Night,
            level => Self::Cave(level.parse().ok()?),
        })
    }

    fn label(self) -> String {
        match self {
            Self::Day => "Jour".into(),
            Self::Topographic => "Topographique".into(),
            Self::Night => "Nuit".into(),
            Self::Cave(level) => format!("Cavernes, couche {level}"),
        }
    }
}

pub(super) struct WorldSource {
    pub title: String,
    pub maps: Vec<MapSource>,
}

pub(super) struct MapSource {
    dimension: i32,
    layer: Layer,
    pub tiles: Vec<TileSource>,
}

impl MapSource {
    pub(super) fn title(&self) -> String {
        let dimension = match self.dimension {
            0 => "Surface".into(),
            -1 => "Nether".into(),
            1 => "End".into(),
            id => format!("DIM{id}"),
        };
        format!("{dimension} · {}", self.layer.label())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct RegionPos {
    pub x: i32,
    pub z: i32,
}

impl RegionPos {
    fn from_png(path: &Path) -> Option<Self> {
        if !path.extension()?.eq_ignore_ascii_case("png") {
            return None;
        }
        let (x, z) = path.file_stem()?.to_str()?.split_once(',')?;
        Some(Self {
            x: x.parse().ok()?,
            z: z.parse().ok()?,
        })
    }
}

#[derive(Clone)]
pub(super) struct TileSource {
    position: RegionPos,
    path: PathBuf,
}

pub(super) struct MapTile {
    pub position: RegionPos,
    pub raster: RasterImage,
}

#[derive(Default)]
pub(super) struct ReadProgress {
    completed: AtomicUsize,
    cancelled: AtomicBool,
}

impl ReadProgress {
    pub(super) fn completed(&self) -> usize {
        self.completed.load(Ordering::Relaxed)
    }

    pub(super) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

pub(super) fn prism_instances() -> Vec<PathBuf> {
    let Some(directory) = dirs::data_local_dir() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(directory.join("PrismLauncher/instances")) else {
        return Vec::new();
    };
    let mut instances = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| data_directory(path).is_some())
        .map(|path| {
            let modified = fs::metadata(path.join("instance.cfg"))
                .and_then(|metadata| metadata.modified())
                .ok();
            (Reverse(modified), path)
        })
        .collect::<Vec<_>>();
    instances.sort();
    instances.into_iter().map(|(_, path)| path).collect()
}

fn data_directory(source: &Path) -> Option<PathBuf> {
    [
        ".minecraft/journeymap/data",
        "minecraft/journeymap/data",
        "journeymap/data",
        "data",
        "",
    ]
    .into_iter()
    .map(|suffix| source.join(suffix))
    .find(|path| path.join("sp").is_dir() || path.join("mp").is_dir())
}

pub(super) fn scan(source: &Path) -> io::Result<Vec<WorldSource>> {
    let root = data_directory(source)
        .ok_or_else(|| io::Error::other("Données JourneyMap introuvables dans ce dossier."))?;
    let mut worlds = Vec::new();
    for (mode, label) in [("sp", "Solo"), ("mp", "Serveur")] {
        let folder = root.join(mode);
        if !folder.is_dir() {
            continue;
        }
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let maps = scan_world(&path)?;
            if !maps.is_empty() {
                worlds.push(WorldSource {
                    title: format!("{} · {label}", entry.file_name().to_string_lossy()),
                    maps,
                });
            }
        }
    }
    worlds.sort_unstable_by(|a, b| a.title.cmp(&b.title));
    if worlds.is_empty() {
        return Err(io::Error::other(
            "JourneyMap n’a encore enregistré aucune tuile dans ce dossier.",
        ));
    }
    Ok(worlds)
}

fn scan_world(world: &Path) -> io::Result<Vec<MapSource>> {
    let mut maps = Vec::new();
    for entry in fs::read_dir(world)? {
        let entry = entry?;
        let Some(dimension) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.strip_prefix("DIM"))
            .and_then(|id| id.parse().ok())
        else {
            continue;
        };
        if !entry.path().is_dir() {
            continue;
        }
        for entry in fs::read_dir(entry.path())? {
            let entry = entry?;
            let Some(layer) = entry.file_name().to_str().and_then(Layer::parse) else {
                continue;
            };
            if !entry.path().is_dir() {
                continue;
            }
            let mut tiles = Vec::new();
            for entry in fs::read_dir(entry.path())? {
                let entry = entry?;
                let path = entry.path();
                if let Some(position) = RegionPos::from_png(&path)
                    && path.is_file()
                {
                    tiles.push(TileSource { position, path });
                }
            }
            if !tiles.is_empty() {
                tiles.sort_unstable_by(|a, b| {
                    (a.position.z, a.position.x)
                        .cmp(&(b.position.z, b.position.x))
                        .then_with(|| a.path.cmp(&b.path))
                });
                tiles.dedup_by_key(|tile| tile.position);
                maps.push(MapSource {
                    dimension,
                    layer,
                    tiles,
                });
            }
        }
    }
    maps.sort_unstable_by_key(|map| (map.dimension != 0, map.dimension, map.layer));
    Ok(maps)
}

pub(super) fn read_tiles(
    sources: Vec<TileSource>,
    progress: &ReadProgress,
) -> io::Result<Vec<MapTile>> {
    let mut tiles = Vec::with_capacity(sources.len());
    let mut pixels = Vec::new();
    for TileSource { position, path } in sources {
        if progress.cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        let raster = read_tile(&path, &mut pixels).map_err(|error| {
            io::Error::other(format!("Tuile JourneyMap « {} » : {error}", path.display()))
        })?;
        tiles.push(MapTile { position, raster });
        progress.completed.store(tiles.len(), Ordering::Relaxed);
    }
    Ok(tiles)
}

fn read_tile(path: &Path, pixels: &mut Vec<u8>) -> io::Result<RasterImage> {
    let png = fs::read(path)?;
    let decoder = PngDecoder::new(Cursor::new(&png)).map_err(io::Error::other)?;
    if decoder.dimensions() != (REGION_SIDE, REGION_SIDE) {
        return Err(io::Error::other(format!(
            "dimensions attendues : {REGION_SIDE} × {REGION_SIDE} pixels"
        )));
    }
    // Validate the pixels before committing the import. Keep the original compressed tiles.
    pixels.resize(decoder.total_bytes() as usize, 0);
    decoder.read_image(pixels).map_err(io::Error::other)?;
    RasterImage::from_png(png).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn reads_signed_regions_and_keeps_worlds_dimensions_and_layers_separate() {
        let instance = tempfile::tempdir().unwrap();
        let data = instance.path().join(".minecraft/journeymap/data");
        let tile = RgbaImage::from_pixel(REGION_SIDE, REGION_SIDE, Rgba([23, 45, 67, 255u8]));
        for (folder, names) in [
            (
                "sp/Monde été/DIM0/day",
                &["2,1.png", "-2,-1.png", "99,99.png.backup"][..],
            ),
            ("sp/Monde été/DIM0/night", &["0,0.png"]),
            ("sp/Monde été/DIM-1/4", &["0,0.png"]),
            ("mp/Serveur/DIM0/topo", &["1,-1.png"]),
        ] {
            let folder = data.join(folder);
            fs::create_dir_all(&folder).unwrap();
            for name in names {
                tile.save_with_format(folder.join(name), image::ImageFormat::Png)
                    .unwrap();
            }
        }

        let worlds = scan(instance.path()).unwrap();
        assert_eq!(scan(&data).unwrap().len(), 2);
        assert_eq!(worlds.len(), 2);
        let solo = &worlds[0];
        assert_eq!(solo.title, "Monde été · Solo");
        assert_eq!(
            solo.maps.iter().map(MapSource::title).collect::<Vec<_>>(),
            [
                "Surface · Jour",
                "Surface · Nuit",
                "Nether · Cavernes, couche 4",
            ]
        );
        assert_eq!(worlds[1].maps[0].title(), "Surface · Topographique");
        let progress = ReadProgress::default();
        let loaded = read_tiles(solo.maps[0].tiles.clone(), &progress).unwrap();
        assert_eq!(progress.completed(), 2);
        assert_eq!(loaded[0].position.x, -2);
        assert_eq!(loaded[0].position.z, -1);
        assert_eq!(loaded[1].position.x, 2);
        assert_eq!(loaded[1].position.z, 1);
        assert_eq!(
            loaded[1].raster.pixel_size(),
            egui::Vec2::splat(REGION_SIDE as f32)
        );

        progress.cancel();
        let result = read_tiles(solo.maps[0].tiles.clone(), &progress);
        assert!(matches!(result, Err(error) if error.kind() == io::ErrorKind::Interrupted));
    }
}
