import React, { useEffect, useMemo, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ChevronLeft, ChevronRight, FileImage, FolderOpen, HelpCircle, Image, Info, LoaderCircle, Moon, Plus, Settings2, Sun, Upload, X } from "lucide-react";
import "./styles.css";

type Format = "jpeg" | "png" | "webp" | "gif";
type Unit = "px" | "in" | "cm" | "mm" | "pt";
type SourceMode = "files" | "folder";
type ResizeMode = "contain" | "crop";
type CropAnchor = "top-left" | "top" | "top-right" | "left" | "center" | "right" | "bottom-left" | "bottom" | "bottom-right";
type Theme = "light" | "dark";
type Quality = "low" | "medium" | "high" | "very-high" | "maximum";
type Settings = { format: Format; unit: Unit; width: number | null; height: number | null; ppi: number; resizeMode: ResizeMode; cropAnchor: CropAnchor; quality: Quality };
type ItemResult = { source: string; output?: string; error?: string };
type Summary = { completed: ItemResult[]; failed: ItemResult[] };
type Message = { title: string; body: string };

const formats: Format[] = ["jpeg", "png", "webp", "gif"];
const formatLabel: Record<Format, string> = { jpeg: "JPEG", png: "PNG", webp: "WebP", gif: "GIF" };
const baseSettings: Settings = { format: "jpeg", unit: "px", width: null, height: null, ppi: 72, resizeMode: "contain", cropAnchor: "center", quality: "high" };
const ppiOptions = [72, 96, 144, 192, 300];
const cropAnchors: { value: CropAnchor; label: string }[] = [
  { value: "top-left", label: "Top left" }, { value: "top", label: "Top" }, { value: "top-right", label: "Top right" },
  { value: "left", label: "Left" }, { value: "center", label: "Center" }, { value: "right", label: "Right" },
  { value: "bottom-left", label: "Bottom left" }, { value: "bottom", label: "Bottom" }, { value: "bottom-right", label: "Bottom right" }
];
const nameOf = (path: string) => path.split(/[\\/]/).pop() || path;
const isCancelledPreview = (error: unknown) => String(error).includes("PREVIEW_CANCELLED");

function App() {
  const [mode, setMode] = useState<SourceMode>("files");
  const [files, setFiles] = useState<string[]>([]);
  const [folder, setFolder] = useState("");
  const [folderFiles, setFolderFiles] = useState<string[]>([]);
  const [outputDir, setOutputDir] = useState("");
  const [settings, setSettings] = useState<Settings>(baseSettings);
  const [activeFile, setActiveFile] = useState("");
  const [preview, setPreview] = useState("");
  const [previewLoading, setPreviewLoading] = useState(false);
  const [working, setWorking] = useState(false);
  const [progress, setProgress] = useState<{ current: number; total: number; file: string } | null>(null);
  const [theme, setTheme] = useState<Theme>(() => localStorage.getItem("coverdrop-theme") === "dark" ? "dark" : "light");
  const [helpOpen, setHelpOpen] = useState(false);
  const [message, setMessage] = useState<Message | null>(null);
  const previewRequests = useRef<string[]>([]);
  const queue = mode === "files" ? files : folderFiles;
  const ready = Boolean(outputDir && queue.length);
  const activeIndex = Math.max(0, queue.indexOf(activeFile));
  const canCrop = Boolean(settings.width && settings.height);
  const hasCustomSize = Boolean(settings.width || settings.height);
  const qualityDisabled = settings.format === "png" || settings.format === "gif";
  const update = <K extends keyof Settings>(key: K, value: Settings[K]) => setSettings((previous) => ({ ...previous, [key]: value }));
  const showError = (source: string, error: unknown) => setMessage({ title: `${source} error`, body: String(error) });

  useEffect(() => {
    invoke<Settings>("get_settings").then(setSettings).catch(() => undefined);
    let unlisten: (() => void) | undefined;
    listen<{ current: number; total: number; file: string }>("conversion-progress", (event) => setProgress(event.payload)).then((stop) => { unlisten = stop; });
    return () => unlisten?.();
  }, []);
  useEffect(() => { document.documentElement.dataset.theme = theme; localStorage.setItem("coverdrop-theme", theme); }, [theme]);
  useEffect(() => {
    const dismiss = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        if (message) setMessage(null);
        else if (helpOpen) setHelpOpen(false);
      }
    };
    window.addEventListener("keydown", dismiss);
    return () => window.removeEventListener("keydown", dismiss);
  }, [helpOpen, message]);
  useEffect(() => {
    for (const requestId of previewRequests.current) void invoke("cancel_pdf_preview", { requestId });
    previewRequests.current = [];
    if (!activeFile) { setPreview(""); setPreviewLoading(false); return; }
    let disposed = false;
    const requestId = crypto.randomUUID();
    previewRequests.current.push(requestId);
    setPreviewLoading(true); setPreview("");
    invoke<string>("get_pdf_preview", { path: activeFile, requestId })
      .then((imagePath) => {
        if (disposed) return;
        setPreview(convertFileSrc(imagePath));
        const neighbors = [queue[activeIndex - 1], queue[activeIndex + 1]].filter(Boolean);
        for (const path of neighbors) {
          const preloadId = crypto.randomUUID();
          previewRequests.current.push(preloadId);
          void invoke<string>("get_pdf_preview", { path, requestId: preloadId }).catch(() => undefined);
        }
      })
      .catch((error) => { if (!disposed && !isCancelledPreview(error)) showError("Preview", error); })
      .finally(() => { if (!disposed) setPreviewLoading(false); });
    return () => {
      disposed = true;
      for (const id of previewRequests.current) void invoke("cancel_pdf_preview", { requestId: id });
      previewRequests.current = [];
    };
  }, [activeFile, activeIndex, queue]);
  useEffect(() => { if (queue.length && !queue.includes(activeFile)) setActiveFile(queue[0]); if (!queue.length) setActiveFile(""); }, [queue, activeFile]);

  async function chooseFiles(append = false) {
    try {
      const picked = await open({ multiple: true, filters: [{ name: "PDF documents", extensions: ["pdf"] }] });
      if (Array.isArray(picked) && picked.length) {
        const next = append ? [...files, ...picked.filter((path) => !files.includes(path))] : picked;
        setMode("files"); setFiles(next); setActiveFile(next[0]);
      }
    } catch (error) { showError("File picker", error); }
  }
  async function chooseFolder() {
    try {
      const picked = await open({ directory: true, multiple: false });
      if (typeof picked === "string") {
        const found = await invoke<string[]>("list_pdfs_in_folder", { folder: picked });
        setMode("folder"); setFolder(picked); setFolderFiles(found); setActiveFile(found[0] || "");
      }
    } catch (error) { showError("Folder picker", error); }
  }
  async function chooseOutput() {
    try {
      const picked = await open({ directory: true, multiple: false, title: "Choose where to save cover images" });
      if (typeof picked === "string") setOutputDir(picked);
    } catch (error) { showError("Save-location picker", error); }
  }
  async function openTaiDev() { try { await openUrl("https://taidev.org"); } catch (error) { showError("TaiDev website", error); } }
  async function generate() {
    if (!ready || working) return;
    setWorking(true); setProgress(null);
    try {
      await invoke("save_settings", { settings });
      const result = await invoke<Summary>("generate_covers", { job: { sourceMode: mode, files, folder: folder || null, outputDir, settings } });
      if (result.failed.length) {
        setMessage({ title: result.completed.length ? "Generation completed with issues" : "Generation failed", body: result.completed.length ? `${result.completed.length} image(s) were created. ${result.failed.length} file(s) failed. ${result.failed[0].error || ""}` : result.failed[0].error || "No images were created." });
      } else {
        setMessage({ title: "Generation complete", body: `${result.completed.length} image(s) were created.` });
      }
    } catch (error) { showError("Conversion", error); }
    finally { setWorking(false); setProgress(null); }
  }
  function removeFile(path: string) { const next = files.filter((file) => file !== path); setFiles(next); if (activeFile === path) setActiveFile(next[0] || ""); }
  const previewSize = settings.width && settings.height ? `${settings.width} × ${settings.height} ${settings.unit}` : settings.width ? `${settings.width} ${settings.unit} wide` : settings.height ? `${settings.height} ${settings.unit} high` : "Original size";
  const ppiLabel = useMemo(() => settings.ppi === 72 ? "72 (Recommended)" : String(settings.ppi), [settings.ppi]);

  return <main className="studio">
    <aside className="sidebar"><div><div className="brand"><span><img src="/coverdrop-logo.png" alt="coverDrop" /></span><div><strong><span>cover</span><b>Drop</b></strong><small>PDF cover extractor</small></div></div><section className="queue"><div className="queue-head"><strong>Selected PDFs <em>{queue.length}</em></strong><button onClick={() => mode === "files" ? chooseFiles(true) : chooseFolder()}><Plus size={14}/> Add more</button></div>{queue.length ? <div className="queue-list">{queue.map((file, index) => <button className={file === activeFile ? "queue-item active" : "queue-item"} onClick={() => setActiveFile(file)} key={file}><span className="mini-cover"><FileImage size={17}/></span><span><strong>{nameOf(file)}</strong><small>{file === activeFile ? "Preview selected" : `PDF ${index + 1}`}</small></span>{mode === "files" ? <i onClick={(event) => { event.stopPropagation(); removeFile(file); }}><X size={13}/></i> : null}</button>)}</div> : <button className="empty-queue" onClick={() => chooseFiles()}><Upload size={18}/><span>Add PDF files to begin</span></button>}</section></div><div className="sidebar-bottom"><button className="icon-button" onClick={() => setTheme(theme === "light" ? "dark" : "light")} title="Switch theme">{theme === "light" ? <Moon size={18}/> : <Sun size={18}/>}</button><button className="icon-button" onClick={() => setHelpOpen(true)} title="Help"><HelpCircle size={18}/></button></div></aside>
    <section className="preview-column"><header className="preview-header"><div className="preview-heading"><Image size={18}/><div><strong>Preview</strong><span>{queue.length ? `Cover ${activeIndex + 1} of ${queue.length}` : "First page cover preview"}</span></div></div>{queue.length > 1 ? <div className="pager"><button disabled={activeIndex === 0} onClick={() => setActiveFile(queue[activeIndex - 1])}><ChevronLeft size={18}/></button><b>{activeIndex + 1} / {queue.length}</b><button disabled={activeIndex === queue.length - 1} onClick={() => setActiveFile(queue[activeIndex + 1])}><ChevronRight size={18}/></button></div> : null}</header><div className="preview-stage">{previewLoading ? <LoaderCircle className="spin" size={28}/> : preview ? <>{hasCustomSize ? <span className="size-badge top">{previewSize}</span> : null}<div className={settings.resizeMode === "crop" && canCrop ? "cover-frame crop-active" : "cover-frame"}><img src={preview} alt={`Preview of ${nameOf(activeFile)}`}/></div>{settings.resizeMode === "crop" && canCrop ? <span className="crop-label">Crop preview · {cropAnchors.find((anchor) => anchor.value === settings.cropAnchor)?.label}</span> : null}</> : <div className="preview-empty"><Image size={36}/><strong>Your selected cover will appear here</strong><span>Choose one or more PDF files to preview page one.</span></div>}</div><div className="preview-meta"><span>{activeFile ? nameOf(activeFile) : "No PDF selected"}</span></div></section>
    <aside className="inspector"><section className="inspector-body"><div className="inspector-heading"><Settings2 size={18}/><div><strong>Export settings</strong><span>Choose the output size and format.</span></div></div><div className="format-row"><label>Format<select value={settings.format} onChange={(event) => update("format", event.target.value as Format)}>{formats.map((format) => <option key={format} value={format}>{formatLabel[format]}</option>)}</select></label><label>Units<select value={settings.unit} onChange={(event) => update("unit", event.target.value as Unit)}><option value="px">px</option><option value="in">in</option><option value="cm">cm</option><option value="mm">mm</option><option value="pt">pt</option></select></label></div><div className="quality-row"><label className="quality-field">Image quality<select disabled={qualityDisabled} value={qualityDisabled ? "automatic" : settings.quality} onChange={(event) => update("quality", event.target.value as Quality)}>{qualityDisabled ? <option value="automatic">Automatic</option> : <><option value="low">Low</option><option value="medium">Medium</option><option value="high">High (Recommended)</option><option value="very-high">Very High</option><option value="maximum">Maximum</option></>}</select></label><label className="quality-field">Resolution (PPI)<select aria-label="Resolution (PPI)" value={settings.ppi} onChange={(event) => update("ppi", Number(event.target.value))}>{ppiOptions.map((ppi) => <option key={ppi} value={ppi}>{ppi === 72 ? "72 (Recommended)" : ppi}</option>)}</select></label></div><div className="dimension-fields"><label>Width<span><input inputMode="decimal" step="any" placeholder="Auto" value={settings.width ?? ""} onChange={(event) => update("width", event.target.value ? Number(event.target.value) : null)}/><b>{settings.unit}</b></span></label><label>Height<span><input inputMode="decimal" step="any" placeholder="Auto" value={settings.height ?? ""} onChange={(event) => update("height", event.target.value ? Number(event.target.value) : null)}/><b>{settings.unit}</b></span></label></div><p className="inspector-note">Automatic-size exports render at {ppiLabel}. Explicit pixel dimensions remain exact.</p>{hasCustomSize ? <div className="crop-section"><div className="crop-heading"><Settings2 size={16}/><strong>Crop options</strong></div><label>Sizing</label><div className="fit-toggle"><button className={settings.resizeMode !== "crop" ? "active" : ""} onClick={() => update("resizeMode", "contain")}><strong>Fit</strong><small>Scale to fit</small></button><button className={settings.resizeMode === "crop" ? "active" : ""} disabled={!canCrop} onClick={() => update("resizeMode", "crop")}><strong>Fill</strong><small>Fill and crop</small></button></div><label>Crop anchor</label><div className="anchor-grid">{cropAnchors.map((anchor) => <button key={anchor.value} aria-label={anchor.label} title={anchor.label} className={settings.cropAnchor === anchor.value ? "active" : ""} onClick={() => update("cropAnchor", anchor.value)}><i/></button>)}</div><button className="reset-crop" onClick={() => { update("resizeMode", "contain"); update("cropAnchor", "center"); }}>Reset crop</button><p className="inspector-note">{canCrop ? "Crop starts from the selected anchor position." : "Enter a width and height to enable crop."}</p></div> : null}</section><div className="output-path"><div className="output-path-head"><strong>Save to</strong></div><button className="output-location" onClick={chooseOutput} aria-label="Choose a save location"><FolderOpen size={16}/><span title={outputDir}>{outputDir || "Choose a save location"}</span><b>Browse</b></button></div><button className="generate" disabled={!ready || working} onClick={generate}>{working ? "Generating..." : "Generate"}</button>{working && progress ? <div className="progress"><span>{progress.file}</span><i style={{ width: `${(progress.current / progress.total) * 100}%` }}/></div> : null}</aside>
    <footer><span>Developed by</span><button onClick={openTaiDev}>TaiDev</button></footer>
    {helpOpen ? <div className="help-backdrop" onMouseDown={() => setHelpOpen(false)}><section className="help-dialog" role="dialog" aria-modal="true" aria-labelledby="help-title" onMouseDown={(event) => event.stopPropagation()}><header><span className="help-icon"><HelpCircle size={21}/></span><div><h2 id="help-title">Quick start</h2><p>Extract first-page covers in a few steps.</p></div><button className="help-close" onClick={() => setHelpOpen(false)} aria-label="Close help"><X size={18}/></button></header><ol className="help-steps"><li><b>1</b><div><strong>Add PDFs</strong><span>Choose individual PDF files or a folder. The first page becomes the cover preview.</span></div></li><li><b>2</b><div><strong>Choose where to save</strong><span>Select an output folder. Folder batches preserve the source subfolder structure.</span></div></li><li><b>3</b><div><strong>Set output options</strong><span>Choose a format, resolution, size, and quality.</span></div></li></ol><div className="help-tip"><strong>Useful tip</strong><p>Use Fill and Crop only after entering both width and height. Choose an anchor to control which part of the cover is kept.</p></div><button className="help-done" onClick={() => setHelpOpen(false)}>Got it</button></section></div> : null}
    {message ? <div className="help-backdrop" onMouseDown={() => setMessage(null)}><section className="help-dialog message-dialog" role="alertdialog" aria-modal="true" aria-labelledby="message-title" onMouseDown={(event) => event.stopPropagation()}><header><span className="help-icon message-icon"><Info size={21}/></span><div><h2 id="message-title">{message.title}</h2><p>{message.body}</p></div><button className="help-close" onClick={() => setMessage(null)} aria-label="Close message"><X size={18}/></button></header><button className="help-done" onClick={() => setMessage(null)}>OK</button></section></div> : null}
  </main>;
}

createRoot(document.getElementById("root")!).render(<App />);
