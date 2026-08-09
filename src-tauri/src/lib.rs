use image::{codecs::jpeg::JpegEncoder, DynamicImage, ImageEncoder, ImageFormat};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::Cursor,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager, State};
use uuid::Uuid;
use walkdir::WalkDir;

const DEFAULT_PPI: u32 = 72;
const VALID_PPIS: [u32; 5] = [72, 96, 144, 192, 300];
const MAX_OUTPUT_DIMENSION: u32 = 10_000;
const MAX_OUTPUT_PIXELS: u64 = 40_000_000;
const MAX_RENDER_SECONDS: u64 = 90;
const MAX_RENDER_SIDE: u32 = 8_000;
const PREVIEW_MAX_SIDE: u32 = 1_400;
const PREVIEW_QUALITY: u8 = 82;
const PREVIEW_CACHE_VERSION: &str = "preview-jpeg-v1";
const PREVIEW_CACHE_LIMIT: usize = 256;
const PREVIEW_MAX_AGE_DAYS: u64 = 30;
const MAX_BATCH_FILES: usize = 10_000;
const CANCELLED_PREVIEW: &str = "PREVIEW_CANCELLED";

#[derive(Clone, Deserialize, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
struct Settings {
    format: String,
    unit: String,
    width: Option<f64>,
    height: Option<f64>,
    ppi: u32,
    resize_mode: String,
    crop_anchor: String,
    quality: String,
    #[serde(default)]
    ppi_migrated: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            format: "jpeg".into(),
            unit: "px".into(),
            width: None,
            height: None,
            ppi: DEFAULT_PPI,
            resize_mode: "contain".into(),
            crop_anchor: "center".into(),
            quality: "high".into(),
            ppi_migrated: true,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Job {
    source_mode: String,
    files: Vec<String>,
    folder: Option<String>,
    output_dir: String,
    settings: Settings,
}

#[derive(Serialize)]
struct ItemResult {
    source: String,
    output: Option<String>,
    error: Option<String>,
}

#[derive(Serialize)]
struct Summary {
    completed: Vec<ItemResult>,
    failed: Vec<ItemResult>,
}

#[derive(Clone, Serialize)]
struct Progress {
    current: usize,
    total: usize,
    file: String,
}

#[derive(Default)]
struct PreviewState {
    requests: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl PreviewState {
    fn begin(&self, request_id: &str) -> Result<Arc<AtomicBool>, String> {
        let cancellation = Arc::new(AtomicBool::new(false));
        if let Some(previous) = self
            .requests
            .lock()
            .map_err(|_| "Preview state is unavailable.".to_string())?
            .insert(request_id.to_string(), cancellation.clone())
        {
            previous.store(true, Ordering::Release);
        }
        Ok(cancellation)
    }

    fn cancel(&self, request_id: &str) {
        if let Ok(requests) = self.requests.lock() {
            if let Some(cancellation) = requests.get(request_id) {
                cancellation.store(true, Ordering::Release);
            }
        }
    }

    fn finish(&self, request_id: &str) {
        if let Ok(mut requests) = self.requests.lock() {
            requests.remove(request_id);
        }
    }
}

fn settings_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("settings.json"))
}

fn migrate_settings(mut settings: Settings) -> (Settings, bool) {
    if !settings.ppi_migrated && settings.ppi == 150 {
        settings.ppi = DEFAULT_PPI;
        settings.ppi_migrated = true;
        return (settings, true);
    }
    if !settings.ppi_migrated {
        settings.ppi_migrated = true;
        return (settings, true);
    }
    (settings, false)
}

#[tauri::command]
fn get_settings(app: AppHandle) -> Result<Settings, String> {
    let path = settings_path(&app)?;
    if !path.exists() {
        return Ok(Settings::default());
    }
    let loaded: Settings = serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let (settings, changed) = migrate_settings(loaded);
    if changed {
        fs::write(
            path,
            serde_json::to_vec_pretty(&settings).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(settings)
}

#[tauri::command]
fn save_settings(app: AppHandle, mut settings: Settings) -> Result<(), String> {
    validate_settings(&settings)?;
    settings.ppi_migrated = true;
    fs::write(
        settings_path(&app)?,
        serde_json::to_vec_pretty(&settings).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

fn is_pdf(path: &Path) -> bool {
    path.extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| x.eq_ignore_ascii_case("pdf"))
}

fn validate_pdf_file(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err("The selected PDF no longer exists.".into());
    }
    if !is_pdf(path) {
        return Err("Only PDF files can be processed.".into());
    }
    Ok(())
}

fn gather_files(job: &Job) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    if !matches!(job.source_mode.as_str(), "files" | "folder") {
        return Err("Unsupported source mode.".into());
    }
    if job.source_mode == "files" {
        if job.files.len() > MAX_BATCH_FILES {
            return Err(
                "This batch contains more than 10,000 PDFs. Split it into smaller batches.".into(),
            );
        }
        return Ok(job
            .files
            .iter()
            .map(|file| (PathBuf::from(file), PathBuf::new()))
            .collect());
    }
    let root = PathBuf::from(job.folder.as_ref().ok_or("No source folder selected")?);
    if !root.is_dir() {
        return Err("The selected source folder no longer exists.".into());
    }
    Ok(WalkDir::new(&root)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file() && is_pdf(entry.path()))
        .map(|entry| {
            let source = entry.into_path();
            let relative = source
                .parent()
                .and_then(|parent| parent.strip_prefix(&root).ok())
                .unwrap_or(Path::new(""))
                .to_path_buf();
            (source, relative)
        })
        .take(MAX_BATCH_FILES + 1)
        .collect())
}

#[tauri::command]
fn list_pdfs_in_folder(folder: String) -> Result<Vec<String>, String> {
    let root = PathBuf::from(folder);
    if !root.is_dir() {
        return Err("The selected source folder no longer exists.".into());
    }
    Ok(WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file() && is_pdf(entry.path()))
        .map(|entry| entry.into_path().display().to_string())
        .take(MAX_BATCH_FILES + 1)
        .collect())
}

fn output_extension(format: &str) -> Result<&'static str, String> {
    match format {
        "jpeg" | "jpg" => Ok("jpg"),
        "png" => Ok("png"),
        "webp" => Ok("webp"),
        "gif" => Ok("gif"),
        _ => Err("Unsupported image format".into()),
    }
}

fn reserve_unique_output(dir: &Path, stem: &str, extension: &str) -> Result<PathBuf, String> {
    for number in 1..=100_000 {
        let suffix = if number == 1 {
            String::new()
        } else {
            format!("-{number}")
        };
        let candidate = dir.join(format!("{stem}{suffix}.{extension}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => return Ok(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("Could not reserve an output filename: {error}")),
        }
    }
    Err("Could not find an available output filename.".into())
}

fn renderer(app: &AppHandle) -> Result<PathBuf, String> {
    if cfg!(debug_assertions) {
        if let Ok(value) = std::env::var("PDFTOPPM_PATH") {
            return Ok(PathBuf::from(value));
        }
    }
    let name = if cfg!(target_os = "windows") {
        "pdftoppm.exe"
    } else {
        "pdftoppm"
    };
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    if let Ok(resource_dir) = app.path().resource_dir() {
        let platform_dir = resource_dir.join("binaries").join(&platform);
        let bundled = if cfg!(target_os = "windows") {
            platform_dir.join("bin").join(name)
        } else {
            platform_dir.join(name)
        };
        if bundled.is_file() {
            return Ok(bundled);
        }
    }
    if cfg!(debug_assertions) {
        let development = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("binaries")
            .join(&platform)
            .join(if cfg!(target_os = "windows") {
                "bin"
            } else {
                ""
            })
            .join(name);
        if development.is_file() {
            return Ok(development);
        }
        return Ok(PathBuf::from(name));
    }
    Err(
        "CoverDrop's PDF renderer is missing from this installation. Please reinstall the app."
            .into(),
    )
}

struct TempDirectory(PathBuf);

impl TempDirectory {
    fn new() -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!("coverdrop-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(Self(path))
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RenderFormat {
    Jpeg,
    Png,
}

impl RenderFormat {
    fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
        }
    }
}

struct RenderedPage {
    path: PathBuf,
    _temp_dir: TempDirectory,
}

fn hidden_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

fn render_first_page(
    app: &AppHandle,
    source: &Path,
    ppi: u32,
    max_side: Option<u32>,
    format: RenderFormat,
    jpeg_quality: u8,
    cancellation: Option<&AtomicBool>,
) -> Result<RenderedPage, String> {
    render_first_page_with_renderer(
        &renderer(app)?,
        source,
        ppi,
        max_side,
        format,
        jpeg_quality,
        cancellation,
    )
}

fn render_first_page_with_renderer(
    renderer_path: &Path,
    source: &Path,
    ppi: u32,
    max_side: Option<u32>,
    format: RenderFormat,
    jpeg_quality: u8,
    cancellation: Option<&AtomicBool>,
) -> Result<RenderedPage, String> {
    let temp_dir = TempDirectory::new()?;
    let prefix = temp_dir.0.join("page");
    let mut command = hidden_command(renderer_path);
    command.args(["-f", "1", "-l", "1", "-singlefile", "-r", &ppi.to_string()]);
    match format {
        RenderFormat::Jpeg => {
            command.args([
                "-jpeg",
                "-jpegopt",
                &format!("quality={jpeg_quality},optimize=y"),
            ]);
        }
        RenderFormat::Png => {
            command.arg("-png");
        }
    }
    if let Some(side) = max_side {
        command.args(["-scale-to", &side.min(MAX_RENDER_SIDE).to_string()]);
    }
    command.arg(source).arg(&prefix);
    let mut child = command
        .spawn()
        .map_err(|e| format!("Could not start the PDF renderer: {e}"))?;
    let started = Instant::now();
    let status = loop {
        if cancellation.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(CANCELLED_PREVIEW.into());
        }
        if let Some(status) = child
            .try_wait()
            .map_err(|e| format!("Could not monitor the PDF renderer: {e}"))?
        {
            break status;
        }
        if started.elapsed() >= Duration::from_secs(MAX_RENDER_SECONDS) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("The PDF renderer timed out after 90 seconds.".into());
        }
        thread::sleep(Duration::from_millis(35));
    };
    if !status.success() {
        return Err("The PDF could not be rendered. It may be encrypted or damaged.".into());
    }
    let output = temp_dir.0.join(format!("page.{}", format.extension()));
    if !output.is_file() {
        return Err("The PDF has no renderable first page.".into());
    }
    Ok(RenderedPage {
        path: output,
        _temp_dir: temp_dir,
    })
}

fn preview_cache_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let directory = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("previews");
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    Ok(directory)
}

fn preview_cache_key(source: &Path) -> Result<String, String> {
    let canonical = source.canonicalize().map_err(|e| e.to_string())?;
    let metadata = canonical.metadata().map_err(|e| e.to_string())?;
    let modified = metadata
        .modified()
        .map_err(|e| e.to_string())?
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let mut hasher = Sha256::new();
    hasher.update(PREVIEW_CACHE_VERSION.as_bytes());
    hasher.update(canonical.as_os_str().to_string_lossy().as_bytes());
    hasher.update(metadata.len().to_le_bytes());
    hasher.update(modified.to_le_bytes());
    Ok(format!("{:x}", hasher.finalize()))
}

fn maintain_preview_cache(directory: &Path) {
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(PREVIEW_MAX_AGE_DAYS * 24 * 60 * 60))
        .unwrap_or(UNIX_EPOCH);
    let mut files: Vec<(PathBuf, SystemTime)> = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let modified = entry.metadata().ok()?.modified().ok()?;
            if modified < cutoff {
                let _ = fs::remove_file(path);
                None
            } else if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("jpg"))
            {
                Some((path, modified))
            } else {
                None
            }
        })
        .collect();
    files.sort_by_key(|(_, modified)| std::cmp::Reverse(*modified));
    for (path, _) in files.into_iter().skip(PREVIEW_CACHE_LIMIT) {
        let _ = fs::remove_file(path);
    }
}

fn create_pdf_preview(
    app: &AppHandle,
    source: &Path,
    cancellation: &AtomicBool,
) -> Result<String, String> {
    validate_pdf_file(source)?;
    let cache_dir = preview_cache_dir(app)?;
    let cache_path = cache_dir.join(format!("{}.jpg", preview_cache_key(source)?));
    maintain_preview_cache(&cache_dir);
    if cache_path.is_file() && cache_path.metadata().is_ok_and(|meta| meta.len() > 0) {
        return Ok(cache_path.display().to_string());
    }
    let rendered = render_first_page(
        app,
        source,
        96,
        Some(PREVIEW_MAX_SIDE),
        RenderFormat::Jpeg,
        PREVIEW_QUALITY,
        Some(cancellation),
    )?;
    if cancellation.load(Ordering::Acquire) {
        return Err(CANCELLED_PREVIEW.into());
    }
    match fs::rename(&rendered.path, &cache_path) {
        Ok(()) => {}
        Err(_) if cache_path.is_file() => {}
        Err(error) => return Err(format!("Could not cache the preview: {error}")),
    }
    maintain_preview_cache(&cache_dir);
    Ok(cache_path.display().to_string())
}

#[tauri::command]
async fn get_pdf_preview(
    app: AppHandle,
    state: State<'_, PreviewState>,
    path: String,
    request_id: String,
) -> Result<String, String> {
    let cancellation = state.begin(&request_id)?;
    let app_for_work = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        create_pdf_preview(&app_for_work, Path::new(&path), &cancellation)
    })
    .await
    .map_err(|e| format!("Preview task failed: {e}"))?;
    state.finish(&request_id);
    result
}

#[tauri::command]
fn cancel_pdf_preview(state: State<'_, PreviewState>, request_id: String) {
    state.cancel(&request_id);
}

fn converted_dimension(value: Option<f64>, unit: &str, ppi: u32) -> Option<u32> {
    value
        .map(|number| match unit {
            "in" => number * ppi as f64,
            "cm" => (number / 2.54) * ppi as f64,
            "mm" => (number / 25.4) * ppi as f64,
            "pt" => (number / 72.0) * ppi as f64,
            _ => number,
        })
        .filter(|number| number.is_finite() && *number > 0.0)
        .map(|number| number.round().clamp(1.0, MAX_OUTPUT_DIMENSION as f64) as u32)
}

fn output_dimensions(settings: &Settings) -> (Option<u32>, Option<u32>) {
    (
        converted_dimension(settings.width, &settings.unit, settings.ppi),
        converted_dimension(settings.height, &settings.unit, settings.ppi),
    )
}

fn validate_settings(settings: &Settings) -> Result<(), String> {
    output_extension(&settings.format)?;
    if !VALID_PPIS.contains(&settings.ppi) {
        return Err("Unsupported resolution. Choose 72, 96, 144, 192, or 300 PPI.".into());
    }
    if !matches!(settings.unit.as_str(), "px" | "in" | "cm" | "mm" | "pt") {
        return Err("Unsupported size unit.".into());
    }
    let (width, height) = output_dimensions(settings);
    if width
        .zip(height)
        .is_some_and(|(w, h)| (w as u64) * (h as u64) > MAX_OUTPUT_PIXELS)
    {
        return Err(
            "The requested image is too large. Use dimensions below 40 million pixels.".into(),
        );
    }
    Ok(())
}

fn anchored_offset(extra: u32, anchor: &str, start: &str, end: &str) -> u32 {
    if anchor.contains(start) {
        0
    } else if anchor.contains(end) {
        extra
    } else {
        extra / 2
    }
}

fn crop_to_size(image: DynamicImage, width: u32, height: u32, anchor: &str) -> DynamicImage {
    let scale = (width as f64 / image.width() as f64).max(height as f64 / image.height() as f64);
    let scaled_width = ((image.width() as f64 * scale).ceil() as u32).max(width);
    let scaled_height = ((image.height() as f64 * scale).ceil() as u32).max(height);
    let resized = image.resize_exact(
        scaled_width,
        scaled_height,
        image::imageops::FilterType::Lanczos3,
    );
    let x = anchored_offset(scaled_width - width, anchor, "left", "right");
    let y = anchored_offset(scaled_height - height, anchor, "top", "bottom");
    DynamicImage::ImageRgba8(image::imageops::crop_imm(&resized, x, y, width, height).to_image())
}

fn resize_for_settings(image: DynamicImage, settings: &Settings) -> DynamicImage {
    let (width, height) = output_dimensions(settings);
    match settings.resize_mode.as_str() {
        "crop" if width.is_some() && height.is_some() => crop_to_size(
            image,
            width.unwrap(),
            height.unwrap(),
            &settings.crop_anchor,
        ),
        _ => match (width, height) {
            (Some(width), Some(height)) => {
                image.resize(width, height, image::imageops::FilterType::Lanczos3)
            }
            (Some(width), None) => {
                let height =
                    ((image.height() as f64 / image.width() as f64) * width as f64).round() as u32;
                image.resize_exact(width, height.max(1), image::imageops::FilterType::Lanczos3)
            }
            (None, Some(height)) => {
                let width =
                    ((image.width() as f64 / image.height() as f64) * height as f64).round() as u32;
                image.resize_exact(width.max(1), height, image::imageops::FilterType::Lanczos3)
            }
            _ => image,
        },
    }
}

fn quality_value(quality: &str) -> u8 {
    match quality {
        "low" => 60,
        "medium" => 75,
        "very-high" => 92,
        "maximum" => 100,
        _ => 85,
    }
}

fn write_image(
    image: DynamicImage,
    output: &Path,
    format: &str,
    quality: &str,
) -> Result<(), String> {
    if matches!(format, "jpeg" | "jpg") {
        let mut bytes = Cursor::new(Vec::new());
        JpegEncoder::new_with_quality(&mut bytes, quality_value(quality))
            .write_image(
                image.as_bytes(),
                image.width(),
                image.height(),
                image.color().into(),
            )
            .map_err(|e| format!("Could not encode JPEG: {e}"))?;
        return fs::write(output, bytes.into_inner()).map_err(|e| e.to_string());
    }
    if format == "webp" {
        let rgba = image.to_rgba8();
        let encoded = webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height())
            .encode(quality_value(quality) as f32);
        return fs::write(output, &encoded[..]).map_err(|e| e.to_string());
    }
    let image_format = match format {
        "png" => ImageFormat::Png,
        "gif" => ImageFormat::Gif,
        _ => return Err("Unsupported image format".into()),
    };
    let mut bytes = Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image_format)
        .map_err(|e| format!("Could not encode image: {e}"))?;
    fs::write(output, bytes.into_inner()).map_err(|e| e.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ExportPlan {
    direct_format: Option<RenderFormat>,
    render_side: Option<u32>,
    workers: usize,
}

fn render_budget(settings: &Settings) -> Option<u32> {
    let (width, height) = output_dimensions(settings);
    let largest = width.into_iter().chain(height).max()?;
    let allowance = if settings.resize_mode == "crop" && width.is_some() && height.is_some() {
        1.5
    } else {
        1.25
    };
    Some(((largest as f64 * allowance).ceil() as u32).clamp(1, MAX_RENDER_SIDE))
}

fn export_plan(settings: &Settings) -> ExportPlan {
    let custom = settings.width.is_some() || settings.height.is_some();
    let direct_format = if custom {
        None
    } else {
        match settings.format.as_str() {
            "jpeg" | "jpg" => Some(RenderFormat::Jpeg),
            "png" => Some(RenderFormat::Png),
            _ => None,
        }
    };
    let lightweight =
        !custom && matches!(settings.format.as_str(), "jpeg" | "jpg" | "png") && settings.ppi <= 96;
    ExportPlan {
        direct_format,
        render_side: render_budget(settings),
        workers: if lightweight { 4 } else { 2 },
    }
}

fn process_one(
    app: &AppHandle,
    source: &Path,
    relative_dir: &Path,
    output_root: &Path,
    settings: &Settings,
    plan: ExportPlan,
) -> Result<PathBuf, String> {
    validate_pdf_file(source)?;
    let target_dir = output_root.join(relative_dir);
    fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
    let stem = source
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("cover");
    let destination =
        reserve_unique_output(&target_dir, stem, output_extension(&settings.format)?)?;
    let result = (|| {
        let render_format = plan.direct_format.unwrap_or(RenderFormat::Png);
        let rendered = render_first_page(
            app,
            source,
            settings.ppi,
            plan.render_side,
            render_format,
            quality_value(&settings.quality),
            None,
        )?;
        if plan.direct_format.is_some() {
            fs::copy(&rendered.path, &destination)
                .map_err(|e| format!("Could not write the rendered image: {e}"))?;
        } else {
            let image = image::open(&rendered.path)
                .map_err(|e| format!("Could not read the rendered page: {e}"))?;
            write_image(
                resize_for_settings(image, settings),
                &destination,
                &settings.format,
                &settings.quality,
            )?;
        }
        Ok(destination.clone())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&destination);
    }
    result
}

fn generate_covers_blocking(app: AppHandle, job: Job) -> Result<Summary, String> {
    validate_settings(&job.settings)?;
    let files = gather_files(&job)?;
    if files.is_empty() {
        return Err("No PDF files were found.".into());
    }
    if files.len() > MAX_BATCH_FILES {
        return Err(
            "This batch contains more than 10,000 PDFs. Split it into smaller batches.".into(),
        );
    }
    let output_root = PathBuf::from(&job.output_dir);
    fs::create_dir_all(&output_root).map_err(|e| e.to_string())?;
    let total = files.len();
    let files = Arc::new(files);
    let settings = Arc::new(job.settings);
    let output_root = Arc::new(output_root);
    let next = Arc::new(AtomicUsize::new(0));
    let finished = Arc::new(AtomicUsize::new(0));
    let results = Arc::new(Mutex::new(Vec::<(usize, ItemResult)>::with_capacity(total)));
    let plan = export_plan(&settings);
    let workers = plan.workers.min(total).max(1);
    thread::scope(|scope| {
        for _ in 0..workers {
            let files = Arc::clone(&files);
            let settings = Arc::clone(&settings);
            let output_root = Arc::clone(&output_root);
            let next = Arc::clone(&next);
            let finished = Arc::clone(&finished);
            let results = Arc::clone(&results);
            let app = app.clone();
            scope.spawn(move || loop {
                let index = next.fetch_add(1, Ordering::AcqRel);
                let Some((source, relative_dir)) = files.get(index) else {
                    break;
                };
                let result = process_one(&app, source, relative_dir, &output_root, &settings, plan);
                let item = match result {
                    Ok(output) => ItemResult {
                        source: source.display().to_string(),
                        output: Some(output.display().to_string()),
                        error: None,
                    },
                    Err(error) => ItemResult {
                        source: source.display().to_string(),
                        output: None,
                        error: Some(error),
                    },
                };
                if let Ok(mut collected) = results.lock() {
                    collected.push((index, item));
                }
                let current = finished.fetch_add(1, Ordering::AcqRel) + 1;
                let file = source
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("PDF")
                    .to_string();
                let _ = app.emit(
                    "conversion-progress",
                    Progress {
                        current,
                        total,
                        file,
                    },
                );
            });
        }
    });
    let mut collected = Arc::try_unwrap(results)
        .map_err(|_| "Could not collect conversion results.".to_string())?
        .into_inner()
        .map_err(|_| "Could not collect conversion results.".to_string())?;
    collected.sort_by_key(|(index, _)| *index);
    let mut completed = Vec::new();
    let mut failed = Vec::new();
    for (_, item) in collected {
        if item.error.is_some() {
            failed.push(item);
        } else {
            completed.push(item);
        }
    }
    Ok(Summary { completed, failed })
}

#[tauri::command]
async fn generate_covers(app: AppHandle, job: Job) -> Result<Summary, String> {
    tauri::async_runtime::spawn_blocking(move || generate_covers_blocking(app, job))
        .await
        .map_err(|e| format!("Conversion task failed: {e}"))?
}

pub fn run() {
    tauri::Builder::default()
        .manage(PreviewState::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            list_pdfs_in_folder,
            get_pdf_preview,
            cancel_pdf_preview,
            generate_covers
        ])
        .run(tauri::generate_context!())
        .expect("error while running CoverDrop");
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;

    #[test]
    fn default_ppi_is_72() {
        assert_eq!(Settings::default().ppi, 72);
    }

    #[test]
    fn physical_units_use_selected_ppi() {
        assert_eq!(converted_dimension(Some(1.0), "in", 72), Some(72));
        assert_eq!(converted_dimension(Some(2.54), "cm", 72), Some(72));
        assert_eq!(converted_dimension(Some(25.4), "mm", 72), Some(72));
        assert_eq!(converted_dimension(Some(72.0), "pt", 72), Some(72));
        assert_eq!(converted_dimension(Some(1.0), "in", 300), Some(300));
        assert_eq!(converted_dimension(Some(2.54), "cm", 300), Some(300));
        assert_eq!(converted_dimension(Some(25.4), "mm", 300), Some(300));
        assert_eq!(converted_dimension(Some(72.0), "pt", 300), Some(300));
    }

    #[test]
    fn legacy_150_ppi_is_migrated_once() {
        let old = Settings {
            ppi: 150,
            ppi_migrated: false,
            ..Settings::default()
        };
        let (migrated, changed) = migrate_settings(old);
        assert!(changed);
        assert_eq!(migrated.ppi, 72);
        assert!(migrated.ppi_migrated);
    }

    #[test]
    fn explicitly_selected_ppi_is_preserved() {
        let selected = Settings {
            ppi: 300,
            ppi_migrated: true,
            ..Settings::default()
        };
        let (migrated, changed) = migrate_settings(selected);
        assert!(!changed);
        assert_eq!(migrated.ppi, 300);
    }

    #[test]
    fn small_custom_outputs_use_small_render_budget() {
        let settings = Settings {
            width: Some(120.0),
            height: Some(80.0),
            ..Settings::default()
        };
        assert_eq!(render_budget(&settings), Some(150));
    }

    #[test]
    fn crop_outputs_keep_oversampling() {
        let settings = Settings {
            width: Some(400.0),
            height: Some(300.0),
            resize_mode: "crop".into(),
            ..Settings::default()
        };
        assert_eq!(render_budget(&settings), Some(600));
    }

    #[test]
    fn jpeg_and_png_have_direct_fast_paths() {
        for format in ["jpeg", "png"] {
            let settings = Settings {
                format: format.into(),
                ..Settings::default()
            };
            assert!(export_plan(&settings).direct_format.is_some());
        }
    }

    #[test]
    fn lightweight_jobs_allow_four_workers() {
        let settings = Settings::default();
        assert_eq!(export_plan(&settings).workers, 4);
    }

    #[test]
    fn heavy_jobs_are_limited_to_two_workers() {
        let custom = Settings {
            width: Some(1000.0),
            ..Settings::default()
        };
        let webp = Settings {
            format: "webp".into(),
            ..Settings::default()
        };
        let high_ppi = Settings {
            ppi: 300,
            ..Settings::default()
        };
        assert_eq!(export_plan(&custom).workers, 2);
        assert_eq!(export_plan(&webp).workers, 2);
        assert_eq!(export_plan(&high_ppi).workers, 2);
    }

    #[test]
    fn resize_and_crop_behavior_remains_correct() {
        let fitted = Settings {
            width: Some(200.0),
            height: Some(200.0),
            ..Settings::default()
        };
        assert_eq!(
            resize_for_settings(DynamicImage::new_rgb8(800, 400), &fitted).dimensions(),
            (200, 100)
        );
        let cropped = Settings {
            width: Some(200.0),
            height: Some(200.0),
            resize_mode: "crop".into(),
            crop_anchor: "top".into(),
            ..Settings::default()
        };
        assert_eq!(
            resize_for_settings(DynamicImage::new_rgb8(800, 400), &cropped).dimensions(),
            (200, 200)
        );
    }

    #[test]
    fn duplicate_names_are_reserved_safely() {
        let directory = std::env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir_all(&directory).unwrap();
        let first = reserve_unique_output(&directory, "book", "jpg").unwrap();
        let second = reserve_unique_output(&directory, "book", "jpg").unwrap();
        assert_eq!(first.file_name().unwrap(), "book.jpg");
        assert_eq!(second.file_name().unwrap(), "book-2.jpg");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    #[ignore = "run explicitly with COVERDROP_BENCH_* paths"]
    fn windows_performance_smoke_and_benchmark() {
        let renderer = PathBuf::from(std::env::var("COVERDROP_BENCH_RENDERER").unwrap());
        let normal = PathBuf::from(std::env::var("COVERDROP_BENCH_PDF").unwrap());
        let heavy = PathBuf::from(std::env::var("COVERDROP_BENCH_HEAVY_PDF").unwrap());
        let unicode = PathBuf::from(std::env::var("COVERDROP_BENCH_UNICODE_PDF").unwrap());
        let batch_dir = PathBuf::from(std::env::var("COVERDROP_BENCH_BATCH_DIR").unwrap());

        let started = Instant::now();
        let preview = render_first_page_with_renderer(
            &renderer,
            &normal,
            96,
            Some(PREVIEW_MAX_SIDE),
            RenderFormat::Jpeg,
            PREVIEW_QUALITY,
            None,
        )
        .unwrap();
        let preview_ms = started.elapsed().as_millis();
        assert!(preview.path.metadata().unwrap().len() > 0);

        let started = Instant::now();
        let old_preview = render_first_page_with_renderer(
            &renderer,
            &normal,
            100,
            Some(8_000),
            RenderFormat::Png,
            PREVIEW_QUALITY,
            None,
        )
        .unwrap();
        let old_preview_ms = started.elapsed().as_millis();
        assert!(old_preview.path.metadata().unwrap().len() > 0);
        let cache_copy =
            std::env::temp_dir().join(format!("coverdrop-cache-{}.jpg", Uuid::new_v4()));
        fs::copy(&preview.path, &cache_copy).unwrap();
        let started = Instant::now();
        assert!(cache_copy.is_file() && cache_copy.metadata().unwrap().len() > 0);
        let cached_preview_us = started.elapsed().as_micros();

        let started = Instant::now();
        let default_export = render_first_page_with_renderer(
            &renderer,
            &normal,
            72,
            None,
            RenderFormat::Jpeg,
            quality_value("high"),
            None,
        )
        .unwrap();
        let default_export_ms = started.elapsed().as_millis();
        assert!(default_export.path.metadata().unwrap().len() > 0);

        let started = Instant::now();
        let old_default_render = render_first_page_with_renderer(
            &renderer,
            &normal,
            150,
            Some(8_000),
            RenderFormat::Png,
            PREVIEW_QUALITY,
            None,
        )
        .unwrap();
        let old_default_output =
            std::env::temp_dir().join(format!("coverdrop-old-default-{}.jpg", Uuid::new_v4()));
        write_image(
            image::open(&old_default_render.path).unwrap(),
            &old_default_output,
            "jpeg",
            "high",
        )
        .unwrap();
        let old_default_export_ms = started.elapsed().as_millis();

        let custom_settings = Settings {
            width: Some(1200.0),
            height: Some(800.0),
            ..Settings::default()
        };
        let started = Instant::now();
        let custom_render = render_first_page_with_renderer(
            &renderer,
            &normal,
            custom_settings.ppi,
            render_budget(&custom_settings),
            RenderFormat::Png,
            PREVIEW_QUALITY,
            None,
        )
        .unwrap();
        let custom_output =
            std::env::temp_dir().join(format!("coverdrop-custom-{}.jpg", Uuid::new_v4()));
        let image = image::open(&custom_render.path).unwrap();
        write_image(
            resize_for_settings(image, &custom_settings),
            &custom_output,
            "jpeg",
            "high",
        )
        .unwrap();
        let custom_export_ms = started.elapsed().as_millis();
        let dimensions = image::open(&custom_output).unwrap().dimensions();
        assert!(dimensions.0 <= 1200 && dimensions.1 <= 800);
        assert!(dimensions.0 == 1200 || dimensions.1 == 800);

        let batch_files: Vec<PathBuf> = fs::read_dir(&batch_dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| is_pdf(path))
            .collect();
        assert!(batch_files.len() >= 4);
        let started = Instant::now();
        thread::scope(|scope| {
            for chunk in batch_files.chunks(batch_files.len().div_ceil(4)) {
                let renderer = &renderer;
                scope.spawn(move || {
                    for source in chunk {
                        let rendered = render_first_page_with_renderer(
                            renderer,
                            source,
                            72,
                            None,
                            RenderFormat::Jpeg,
                            quality_value("high"),
                            None,
                        )
                        .unwrap();
                        assert!(rendered.path.metadata().unwrap().len() > 0);
                    }
                });
            }
        });
        let batch_ms = started.elapsed().as_millis();

        for source in [&heavy, &unicode] {
            let rendered = render_first_page_with_renderer(
                &renderer,
                source,
                96,
                Some(PREVIEW_MAX_SIDE),
                RenderFormat::Jpeg,
                PREVIEW_QUALITY,
                None,
            )
            .unwrap();
            assert!(rendered.path.metadata().unwrap().len() > 0);
        }

        let _ = fs::remove_file(cache_copy);
        let _ = fs::remove_file(custom_output);
        let _ = fs::remove_file(old_default_output);
        println!(
            "BENCH old_preview_png_8000_ms={old_preview_ms} preview_uncached_ms={preview_ms} preview_cached_us={cached_preview_us} old_default_png_reencode_ms={old_default_export_ms} default_jpeg_72_ms={default_export_ms} custom_1200x800_ms={custom_export_ms} batch_{}_ms={batch_ms}",
            batch_files.len()
        );
    }
}
