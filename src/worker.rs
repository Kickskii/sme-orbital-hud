use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use notify::{Event, RecursiveMode, Watcher};

use crate::com_profile::ProfileComClient;
use crate::dxcore;
use crate::lcdcfg::{self, HudState};
use crate::renderer::{
    ALL_KEYS, CachedAppRenderAssets, CachedButtonRender, HUD_HEIGHT, HUD_WIDTH, HudRenderer,
    TiffEncoderScratch, encode_tiff_24bpp_into, format_app_title, recolor_icon,
};
use crate::theme::ThemeConfig;

pub enum WorkerCommand {
    UpdateTheme(ThemeConfig),
    SetCompression(bool),
    SetSimulatedPress(Option<String>),
    SetPaused(bool),
    ForceRefresh,
    Shutdown,
}

#[derive(Clone)]
pub struct WorkerSnapshot {
    pub preview_rgba: Vec<u8>,
    pub frame_seq: u64,
    pub active_app: String,
    pub rot: bool,
    pub pan: bool,
    pub dom: bool,
    pub com_connected: bool,
    pub write_paused: bool,
    pub last_tiff_bytes: usize,
    pub last_error: Option<String>,
}

impl Default for WorkerSnapshot {
    fn default() -> Self {
        Self {
            preview_rgba: vec![0u8; (HUD_WIDTH * HUD_HEIGHT * 4) as usize],
            frame_seq: 0,
            active_app: "SpaceMouse Enterprise".to_string(),
            rot: true,
            pan: false,
            dom: false,
            com_connected: false,
            write_paused: false,
            last_tiff_bytes: 0,
            last_error: None,
        }
    }
}

#[derive(Default)]
struct WakeSignal {
    flag: Mutex<bool>,
    cv: Condvar,
}

impl WakeSignal {
    fn notify(&self) {
        if let Ok(mut f) = self.flag.lock() {
            *f = true;
            self.cv.notify_all();
        }
    }

    fn wait_timeout(&self, timeout: Duration) -> bool {
        let Ok(mut f) = self.flag.lock() else {
            return false;
        };
        if *f {
            *f = false;
            return true;
        }
        let (mut guard, _) = self.cv.wait_timeout(f, timeout).expect("condvar");
        let was_signaled = *guard;
        *guard = false;
        was_signaled
    }
}

pub struct WorkerHandle {
    tx: mpsc::Sender<WorkerCommand>,
    wake: Arc<WakeSignal>,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    snapshot: Arc<Mutex<WorkerSnapshot>>,
    exiting: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    pub fn start(
        initial_theme: ThemeConfig,
        initial_compress_tiff: bool,
        write_hardware_tiff: bool,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<WorkerCommand>();
        let wake = Arc::new(WakeSignal::default());
        let repaint_ctx: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
        let snapshot = Arc::new(Mutex::new(WorkerSnapshot::default()));
        let exiting = Arc::new(AtomicBool::new(false));

        let w_wake = Arc::clone(&wake);
        let w_ctx = Arc::clone(&repaint_ctx);
        let w_snap = Arc::clone(&snapshot);
        let w_exit = Arc::clone(&exiting);

        let join = thread::Builder::new()
            .name("hud-render-worker".to_string())
            .spawn(move || {
                run_worker_loop(
                    initial_theme,
                    initial_compress_tiff,
                    write_hardware_tiff,
                    rx,
                    w_wake,
                    w_ctx,
                    w_snap,
                    w_exit,
                );
            })
            .expect("spawn render worker");

        Self {
            tx,
            wake,
            repaint_ctx,
            snapshot,
            exiting,
            join: Some(join),
        }
    }

    pub fn set_repaint_ctx(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.repaint_ctx.lock() {
            *guard = Some(ctx);
        }
    }

    pub fn send(&self, cmd: WorkerCommand) {
        let _ = self.tx.send(cmd);
        self.wake.notify();
    }

    pub fn snapshot(&self) -> WorkerSnapshot {
        self.snapshot
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn shutdown(&mut self) {
        self.exiting.store(true, Ordering::SeqCst);
        let _ = self.tx.send(WorkerCommand::Shutdown);
        self.wake.notify();
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct CachedRawProfile {
    key: String,
    display_title: String,
    app_icon: Option<crate::com_profile::DecodedRgba>,
    buttons: HashMap<String, crate::com_profile::ComButtonData>,
}

#[allow(clippy::too_many_arguments)]
fn run_worker_loop(
    initial_theme: ThemeConfig,
    initial_compress_tiff: bool,
    write_hardware_tiff: bool,
    rx: mpsc::Receiver<WorkerCommand>,
    wake: Arc<WakeSignal>,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    snapshot: Arc<Mutex<WorkerSnapshot>>,
    exiting: Arc<AtomicBool>,
) {
    let cfg_dir = dxcore::tdx_cfg_dir();
    let _ = fs::create_dir_all(&cfg_dir);
    let lcd_cfg = dxcore::lcd_cfg_path();
    let tiff_path = dxcore::tiff_path();

    let last_self_write: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
    let watch_self_write = Arc::clone(&last_self_write);
    let watch_wake = Arc::clone(&wake);
    let mut watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
        if let Ok(ev) = res {
            let has_cfg = ev
                .paths
                .iter()
                .any(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("LCDCfg.xml")));
            let has_tiff = ev.paths.iter().any(|p| {
                p.file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("sp3.lcdcfg.tiff"))
            });
            let recent_self = watch_self_write
                .lock()
                .ok()
                .and_then(|g| *g)
                .is_some_and(|t| t.elapsed() < Duration::from_millis(250));

            if has_cfg
                || ev.paths.is_empty()
                || (write_hardware_tiff && has_tiff && !recent_self)
            {
                watch_wake.notify();
            }
        }
    })
    .ok();

    if let Some(w) = watcher.as_mut() {
        let _ = w.watch(&cfg_dir, RecursiveMode::NonRecursive);
    }

    let mut com = ProfileComClient::new();
    let mut renderer = HudRenderer::new();
    let mut tiff_scratch = write_hardware_tiff.then(TiffEncoderScratch::new);
    let mut tiff_bytes = Vec::new();
    let mut theme = initial_theme;
    let mut compress_tiff = initial_compress_tiff;
    let mut theme_gen: u64 = 1;
    let mut sim_press: Option<String> = None;
    let mut paused = false;

    let mut raw_cache: HashMap<String, CachedRawProfile> = HashMap::new();
    let mut render_cache: HashMap<String, CachedAppRenderAssets> = HashMap::new();

    let mut last_written_meta: Option<(u64, SystemTime)> = None;
    let mut last_tiff_bytes: usize = 0;
    let mut last_hw_state_key = String::new();
    let mut last_preview_key = String::new();
    let mut pending_write = false;
    let mut pending_theme_hw_at: Option<Instant> = None;
    let mut force_refresh = true;
    let mut frame_seq: u64 = 0;

    while !exiting.load(Ordering::SeqCst) {
        let mut theme_changed = false;
        let mut preview_changed = false;
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                WorkerCommand::UpdateTheme(new_t) => {
                    if new_t != theme {
                        theme = new_t;
                        theme_gen = theme_gen.wrapping_add(1);
                        theme_changed = true;
                        renderer.invalidate_base();
                        render_cache.clear();
                    }
                }
                WorkerCommand::SetCompression(c) => {
                    if compress_tiff != c {
                        compress_tiff = c;
                        last_written_meta = None;
                        pending_theme_hw_at = Some(Instant::now());
                    }
                }
                WorkerCommand::SetSimulatedPress(p) => {
                    if sim_press != p {
                        sim_press = p;
                        preview_changed = true;
                    }
                }
                WorkerCommand::SetPaused(p) => {
                    if paused != p {
                        paused = p;
                        if !paused {
                            force_refresh = true;
                        }
                    }
                }
                WorkerCommand::ForceRefresh => {
                    force_refresh = true;
                    raw_cache.clear();
                    render_cache.clear();
                    renderer.invalidate_base();
                }
                WorkerCommand::Shutdown => {
                    return;
                }
            }
        }

        let state = match lcdcfg::read_lcd_cfg_file(&lcd_cfg) {
            Ok(s) => s,
            Err(()) => {
                pending_write = true;
                wake.wait_timeout(Duration::from_millis(10));
                continue;
            }
        };

        // Periodically keep profile synced cleanly when no XML app_name change occurred
        let raw_key = format!(
            "{}|{}|{}",
            state.app_name,
            state.app_exe_path,
            state.button_list.join(",")
        );

        let mut com_err: Option<String> = None;
        if force_refresh || !raw_cache.contains_key(&raw_key) {
            match com.read_active_profile("c633") {
                Ok(prof) => {
                    let match_ok = state.app_name == "SpaceMouse Enterprise"
                        || prof.title.eq_ignore_ascii_case(&state.app_name)
                        || state.app_name.eq_ignore_ascii_case(&prof.id);
                    let final_title = if !prof.title.trim().is_empty() && match_ok {
                        format_app_title(&prof.title)
                    } else {
                        format_app_title(&state.app_name)
                    };
                    let app_icon = prof.app_icon.or_else(|| {
                        if !state.app_exe_path.is_empty() {
                            dxcore::extract_exe_icon_rgba(std::path::Path::new(&state.app_exe_path))
                                .map(|(data, width, height)| crate::com_profile::DecodedRgba {
                                    width,
                                    height,
                                    data,
                                })
                        } else {
                            None
                        }
                    });
                    if raw_cache.len() > 24 {
                        raw_cache.clear();
                    }
                    raw_cache.insert(
                        raw_key.clone(),
                        CachedRawProfile {
                            key: raw_key.clone(),
                            display_title: final_title,
                            app_icon,
                            buttons: prof.buttons,
                        },
                    );
                }
                Err(e) => {
                    com_err = Some(e);
                    if !raw_cache.contains_key(&raw_key) {
                        let app_icon = if !state.app_exe_path.is_empty() {
                            dxcore::extract_exe_icon_rgba(std::path::Path::new(&state.app_exe_path))
                                .map(|(data, width, height)| crate::com_profile::DecodedRgba {
                                    width,
                                    height,
                                    data,
                                })
                        } else {
                            None
                        };
                        raw_cache.insert(
                            raw_key.clone(),
                            CachedRawProfile {
                                key: raw_key.clone(),
                                display_title: format_app_title(&state.app_name),
                                app_icon,
                                buttons: HashMap::new(),
                            },
                        );
                    }
                }
            }
        }

        let raw_profile = raw_cache.get(&raw_key).expect("cached raw");
        let assets_key = format!("{}|{theme_gen}", raw_profile.key);
        if force_refresh || !render_cache.contains_key(&assets_key) {
            if render_cache.len() > 24 {
                render_cache.clear();
            }
            let mut buttons = HashMap::new();
            for &k in &ALL_KEYS {
                if let Some(src) = raw_profile.buttons.get(k) {
                    let normal_icon = src.raw_icon.as_ref().map(|ic| {
                        recolor_icon(ic, theme.icon_light, false, theme.pressed_icon_highlight)
                    });
                    let pressed_icon = src.raw_icon.as_ref().map(|ic| {
                        recolor_icon(
                            ic,
                            theme.pressed_icon_light,
                            theme.pressed_is_bright,
                            theme.pressed_icon_highlight,
                        )
                    });
                    buttons.insert(
                        k.to_string(),
                        CachedButtonRender {
                            label: src.label.clone(),
                            normal_icon,
                            pressed_icon,
                        },
                    );
                }
            }
            render_cache.insert(
                assets_key.clone(),
                CachedAppRenderAssets {
                    display_title: raw_profile.display_title.clone(),
                    app_icon: raw_profile.app_icon.clone(),
                    buttons,
                },
            );
        }

        let assets = render_cache.get(&assets_key).expect("render assets");
        let hw_base_key = format!("{}|{theme_gen}", state.base_key(&raw_profile.key));
        let hw_state_key = format!(
            "{}|{theme_gen}|c={}",
            state.state_key(&raw_profile.key),
            compress_tiff as u8
        );
        let preview_key = format!("{hw_state_key}|sim={}", sim_press.as_deref().unwrap_or(""));

        if theme_changed && write_hardware_tiff {
            // Coalesce rapid UI color/slider drags (50ms) while keeping preview instant
            pending_theme_hw_at = Some(Instant::now() + Duration::from_millis(50));
        }
        let debounce_due = pending_theme_hw_at.is_some_and(|t| Instant::now() >= t);

        let tiff_is_ours = if write_hardware_tiff {
            is_tiff_ours(&tiff_path, last_written_meta)
        } else {
            last_tiff_bytes = fs::metadata(&tiff_path)
                .ok()
                .map(|m| m.len() as usize)
                .unwrap_or(0);
            true
        };
        let state_changed = state.state_key(&raw_profile.key)
            != last_hw_state_key
                .split('|')
                .take(4)
                .collect::<Vec<_>>()
                .join("|");
        let need_hw_render = write_hardware_tiff
            && !paused
            && (!tiff_is_ours
                || pending_write
                || force_refresh
                || debounce_due
                || (hw_state_key != last_hw_state_key && (state_changed || pending_theme_hw_at.is_none())));
        let has_ui = repaint_ctx.lock().ok().is_some_and(|g| g.is_some());
        let need_preview = has_ui
            && (preview_changed || theme_changed || force_refresh || preview_key != last_preview_key);

        if need_hw_render {
            pending_theme_hw_at = None;
            let rgba = renderer.render_frame(
                &hw_base_key,
                &state,
                assets,
                &theme,
                force_refresh || theme_changed,
            );
            if let Some(scratch) = tiff_scratch.as_mut() {
                encode_tiff_24bpp_into(
                    &rgba,
                    HUD_WIDTH,
                    HUD_HEIGHT,
                    compress_tiff,
                    scratch,
                    &mut tiff_bytes,
                );
            }
            last_tiff_bytes = tiff_bytes.len();

            if let Ok(mut g) = last_self_write.lock() {
                *g = Some(Instant::now());
            }
            if write_bytes_quick(&tiff_path, &tiff_bytes) {
                last_written_meta = fs::metadata(&tiff_path)
                    .ok()
                    .and_then(|m| Some((m.len(), m.modified().ok()?)));
                last_hw_state_key = hw_state_key.clone();
                pending_write = false;
            } else {
                pending_write = true;
            }

            if sim_press.is_none() && has_ui {
                update_snapshot(
                    &snapshot,
                    &repaint_ctx,
                    rgba,
                    &mut frame_seq,
                    &raw_profile.display_title,
                    &state,
                    com.is_connected(),
                    paused,
                    last_tiff_bytes,
                    com_err.clone(),
                );
                last_preview_key = preview_key.clone();
            }
        }

        if need_preview && (sim_press.is_some() || paused || !need_hw_render) {
            let mut preview_state = state.clone();
            if let Some(sim) = &sim_press {
                preview_state.pressed_keys.insert(sim.clone());
            }
            let preview_rgba = renderer.render_frame(
                &hw_base_key,
                &preview_state,
                assets,
                &theme,
                force_refresh || theme_changed,
            );
            update_snapshot(
                &snapshot,
                &repaint_ctx,
                preview_rgba,
                &mut frame_seq,
                &raw_profile.display_title,
                &state,
                com.is_connected(),
                paused,
                last_tiff_bytes,
                com_err,
            );
            last_preview_key = preview_key;
        }

        force_refresh = false;

        let wait_dur = if pending_write {
            Duration::from_millis(10)
        } else if let Some(at) = pending_theme_hw_at {
            at.saturating_duration_since(Instant::now()).max(Duration::from_millis(5))
        } else {
            Duration::from_millis(2500)
        };
        wake.wait_timeout(wait_dur);
    }
}

#[allow(clippy::too_many_arguments)]
fn update_snapshot(
    snapshot: &Arc<Mutex<WorkerSnapshot>>,
    repaint_ctx: &Arc<Mutex<Option<egui::Context>>>,
    rgba: Vec<u8>,
    frame_seq: &mut u64,
    active_app: &str,
    state: &HudState,
    com_connected: bool,
    write_paused: bool,
    last_tiff_bytes: usize,
    last_error: Option<String>,
) {
    *frame_seq = frame_seq.wrapping_add(1);
    if let Ok(mut g) = snapshot.lock() {
        g.preview_rgba = rgba;
        g.frame_seq = *frame_seq;
        g.active_app = active_app.to_string();
        g.rot = state.rot;
        g.pan = state.pan;
        g.dom = state.dom;
        g.com_connected = com_connected;
        g.write_paused = write_paused;
        g.last_tiff_bytes = last_tiff_bytes;
        g.last_error = last_error;
    }
    if let Ok(guard) = repaint_ctx.lock()
        && let Some(ctx) = guard.as_ref()
    {
        ctx.request_repaint();
    }
}

fn is_tiff_ours(path: &PathBuf, expected: Option<(u64, SystemTime)>) -> bool {
    let Some((exp_len, exp_mtime)) = expected else {
        return false;
    };
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if meta.len() != exp_len {
        return false;
    }
    meta.modified().is_ok_and(|m| m == exp_mtime)
}

fn write_bytes_quick(path: &PathBuf, data: &[u8]) -> bool {
    for i in 0..2 {
        if fs::write(path, data).is_ok() {
            return true;
        }
        if i == 0 {
            thread::sleep(Duration::from_millis(5));
        }
    }
    false
}
