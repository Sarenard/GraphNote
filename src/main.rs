mod platform_host;

pub use notesgraph_application::document;

struct Options {
    pdf: Option<std::path::PathBuf>,
    time_filter: Option<String>,
    timing_enabled: bool,
}

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_help();
        return std::process::ExitCode::SUCCESS;
    }
    let options = match parse_args(&args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}\n\n{}", usage());
            return std::process::ExitCode::FAILURE;
        }
    };
    if options.timing_enabled {
        notesgraph_profiling::initialize(options.time_filter.as_deref());
    }
    let pdf = options.pdf;
    if let Some(path) = &pdf
        && !notesgraph_application::is_pdf(path)
    {
        eprintln!("NotesGraph : choisissez un fichier PDF à importer.");
        notesgraph_profiling::flush();
        return std::process::ExitCode::FAILURE;
    }
    #[cfg(target_os = "linux")]
    if let Err(error) = notesgraph_platform::desktop::register() {
        eprintln!("NotesGraph : impossible d’associer l’icône au lanceur. {error}");
    }

    let startup_failed = std::cell::Cell::new(false);
    let failed = &startup_failed;
    let options = eframe::NativeOptions {
        stencil_buffer: 8,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([790.0, 480.0])
            .with_app_id(notesgraph_platform::desktop::APP_ID)
            .with_icon(notesgraph_platform::desktop::window_icon()),
        ..Default::default()
    };
    let result = eframe::run_native(
        "NotesGraph",
        options,
        Box::new(move |cc| {
            let host = std::sync::Arc::new(platform_host::PlatformHost::new(cc));
            let Some(path) = pdf else {
                return Ok(Box::new(notesgraph_application::Startup::new(
                    &cc.egui_ctx,
                    failed,
                    host,
                )?));
            };
            let (storage, document) = document::storage::Storage::open_import(&path)?;
            let mut app = notesgraph_application::NotesGraph::new_with_host(
                &cc.egui_ctx,
                storage,
                document,
                host,
            );
            app.import_pdf(&cc.egui_ctx, path)?;
            Ok(Box::new(app))
        }),
    );
    notesgraph_profiling::flush();
    match result {
        Ok(()) if startup_failed.get() => std::process::ExitCode::FAILURE,
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("NotesGraph : {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn parse_args(args: &[std::ffi::OsString]) -> Result<Options, String> {
    let mut options = Options {
        pdf: None,
        time_filter: None,
        timing_enabled: false,
    };
    let mut positional_only = false;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if !positional_only && arg == "--" {
            positional_only = true;
            index += 1;
            continue;
        }
        if !positional_only && arg == "--time" {
            options.timing_enabled = true;
            index += 1;
            if let Some(candidate) = args.get(index)
                && is_time_filter(candidate)
            {
                set_time_filter(&mut options, candidate.to_string_lossy().into_owned())?;
                index += 1;
            }
            continue;
        }
        if !positional_only
            && let Some(value) = arg.to_str().and_then(|arg| arg.strip_prefix("--time="))
        {
            options.timing_enabled = true;
            if !value.is_empty() {
                set_time_filter(&mut options, value.to_owned())?;
            }
            index += 1;
            continue;
        }
        if !positional_only && arg.to_string_lossy().starts_with('-') {
            return Err(format!("Option inconnue : {}", arg.to_string_lossy()));
        }
        if options.pdf.replace(arg.into()).is_some() {
            return Err("Un seul fichier PDF peut être ouvert à la fois.".into());
        }
        index += 1;
    }
    Ok(options)
}

fn set_time_filter(options: &mut Options, filter: String) -> Result<(), String> {
    if options
        .time_filter
        .as_ref()
        .is_some_and(|existing| existing != &filter)
    {
        return Err("Un seul filtre --time peut être fourni.".into());
    }
    options.time_filter = Some(filter);
    Ok(())
}

fn is_time_filter(value: &std::ffi::OsStr) -> bool {
    let Some(value) = value.to_str() else {
        return false;
    };
    let normalized = value.to_ascii_lowercase().replace('\\', "/");
    if normalized.ends_with(".pdf") || normalized.ends_with(".notesgraph") {
        return false;
    }
    normalized.ends_with(".rs")
        || normalized.contains('/')
        || [
            "application",
            "assets",
            "board",
            "document",
            "geometry",
            "imports",
            "media",
            "platform",
            "profiling",
            "storage",
            "ui",
            "ui-components",
        ]
        .iter()
        .any(|crate_name| {
            normalized == *crate_name || normalized == format!("notesgraph-{crate_name}")
        })
}

fn usage() -> &'static str {
    "Usage : notesgraph [--time [crate|fichier.rs]] [fichier.pdf]"
}

fn print_help() {
    println!(
        "{}\n\nOptions :\n  --time [filtre]  Affiche périodiquement les temps des scopes instrumentés.\n                   Le filtre correspond à un nom de crate ou à un chemin/fichier source.\n  -h, --help       Affiche cette aide.",
        usage()
    );
}
