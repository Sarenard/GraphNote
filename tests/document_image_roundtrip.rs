use egui::vec2;
use notesgraph_board::board::{
    camera::Zoom,
    coordinates::WorldPoint,
    items::{ImageBlock, Item, RasterImage, SvgPage},
};
use notesgraph_document::{Document, history::EditHistory};
use notesgraph_storage::{Storage, asset_store};

fn sample() -> RasterImage {
    RasterImage::from_rgba(2, 1, &[200, 150, 100, 50, 20, 40, 60, 255]).unwrap()
}

#[test]
fn storage_roundtrip_keeps_image_assets_lazy_through_undo_history() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("Images.notesgraph");
    let original = sample();
    let image = ImageBlock::new(
        WorldPoint::ZERO,
        Zoom::default(),
        vec2(80.0, 40.0),
        original.clone(),
    );
    let mut document = Document::default();
    let mut history = EditHistory::default();
    assert!(history.put_item(&mut document, None, Item::Image(image)));
    assert!(history.set_image_sampling(&mut document, std::iter::once(0), true));
    assert!(history.set_image_sampling(&mut document, std::iter::once(0), false));
    drop(
        Storage::save_as_with_history(path.clone(), &document, Some(&history), false, false)
            .unwrap(),
    );

    let sidecar = asset_store::directory_for_document(&path).join("assets");
    assert_eq!(std::fs::read_dir(sidecar).unwrap().count(), 1);
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(manifest.get("history").is_none());
    let history_path = asset_store::directory_for_document(&path)
        .join("history")
        .join(manifest["history_ref"].as_str().unwrap());
    let compressed_history = std::fs::File::open(history_path).unwrap();
    let history_json: serde_json::Value =
        serde_json::from_reader(flate2::read::GzDecoder::new(compressed_history)).unwrap();
    assert_eq!(history_json.to_string().matches("\"asset\"").count(), 2);
    assert_eq!(manifest.to_string().matches("\"asset\"").count(), 1);

    let (mut reopened_storage, mut reopened) = Storage::open_file(path, None).unwrap();
    assert!(reopened_storage.history_is_loading());
    reopened.saved_history = Some(reopened_storage.wait_for_history().unwrap().unwrap());
    let mut reopened_history = reopened.take_history();
    let Item::Image(image) = &reopened.active().items()[0] else {
        panic!("image item expected");
    };
    assert!(image.raster().is_file_backed());
    assert!(image.raster() == &original);
    assert!(reopened_history.undo(&mut reopened));
    assert!(reopened_history.undo(&mut reopened));
    let Item::Image(image) = &reopened.active().items()[0] else {
        panic!("image expected after undoing revisions");
    };
    assert!(image.raster().is_file_backed());
    assert!(image.raster() == &original);
    assert!(reopened_history.redo(&mut reopened));
    assert!(reopened_history.redo(&mut reopened));
    let Item::Image(image) = &reopened.active().items()[0] else {
        panic!("image item expected after redo");
    };
    assert!(image.raster().is_file_backed());
    assert_eq!(
        image.raster().load_png().unwrap(),
        original.load_png().unwrap()
    );
}

#[test]
fn embedded_pixels_and_transforms_survive_undo_redo_and_reopening() {
    let raster = sample();
    let image = ImageBlock::new(
        WorldPoint::ZERO,
        Zoom::default(),
        vec2(80.0, 40.0),
        raster.clone(),
    );
    let mut document = Document::default();
    let mut history = EditHistory::default();
    history.put_item(&mut document, None, Item::Image(image.clone()));

    let mut transformed = image.clone();
    transformed.rotation = 90.0;
    transformed.size = vec2(140.0, 70.0);
    history.put_item(&mut document, Some(0), Item::Image(transformed));
    assert!(history.undo(&mut document));
    assert!(document.active().items()[0] == Item::Image(image));
    assert!(history.redo(&mut document));

    let bytes = serde_json::to_vec(&document).unwrap();
    let loaded = Document::read(bytes.as_slice()).unwrap();
    let Item::Image(saved) = &loaded.active().items()[0] else {
        panic!("image attendue");
    };
    assert_eq!(saved.rotation, 90.0);
    assert_eq!(saved.size, vec2(140.0, 70.0));
    assert!(saved.raster() == &raster);
    let png = saved.raster().load_png().unwrap();
    let pixels = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .unwrap()
        .into_rgba8();
    assert_eq!(pixels.as_raw(), &[200, 150, 100, 50, 20, 40, 60, 255]);
}

#[test]
fn svg_contains_both_vector_art_and_embedded_rasters_after_reopening() {
    let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><path d="M0 0H10V10Z"/></svg>"#;
    let (svg, preview) = SvgPage::from_pdf(source.to_owned()).unwrap();
    let image = ImageBlock::new(
        WorldPoint::ZERO,
        Zoom::default(),
        vec2(100.0, 100.0),
        preview,
    )
    .with_svg(svg);
    let mut document = Document::default();
    EditHistory::default().put_item(&mut document, None, Item::Image(image));

    let bytes = serde_json::to_vec(&document).unwrap();
    let loaded = Document::read(bytes.as_slice()).unwrap();
    let item = serde_json::to_value(&loaded.active().items()[0]).unwrap();
    assert_eq!(item["Image"]["svg"].as_str(), Some(source));
}
