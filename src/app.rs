//! Main application window: header, icon rail, category sidebar, tabbed
//! workspace, console and status bar.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea, Sense, Stroke,
};
use egui_extras::{Column, TableBuilder};

use crate::categories::{self, Category, Group};
use crate::cleaner::{self, CleanItem, CleanMsg, CleanReport, DeleteMode};
use crate::history::{self, HistoryEntry, HistoryStore};
use crate::logbook::{Level, LogBook};
use crate::logo;
use crate::safety::{normalize, SafetyPolicy};
use crate::scanner::{self, CategoryScan, Notify, ScanMsg};
use crate::settings::{Settings, SettingsStore};
use crate::theme::{self, *};
use crate::updater::{self, Release};
use crate::util::{format_age, format_bytes, format_count};
use crate::widgets;

/// Width of the invisible resize border around the borderless window.
const RESIZE_MARGIN: f32 = 5.0;

/// Shown in Settings › About (also recorded as `authors` in Cargo.toml).
const DEVELOPER: &str = "Abiraj Vijayanathan";
const GITHUB_USER: &str = "ABIRAJ-JUNIOR";

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Overview,
    Results,
    History,
    Settings,
}

impl View {
    const ALL: [View; 4] = [View::Overview, View::Results, View::History, View::Settings];

    fn label(self) -> &'static str {
        match self {
            View::Overview => "Overview",
            View::Results => "Scan Results",
            View::History => "History",
            View::Settings => "Settings",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            View::Overview => "📊",
            View::Results => "📄",
            View::History => "🕘",
            View::Settings => "⚙",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortCol {
    Name,
    Category,
    Size,
    Modified,
}

struct ScanJob {
    rx: Receiver<ScanMsg>,
    cancel: Arc<AtomicBool>,
    current: String,
    cats_total: usize,
    cats_done: usize,
}

struct CleanJob {
    rx: Receiver<CleanMsg>,
    cancel: Arc<AtomicBool>,
    done: usize,
    total: usize,
    bytes: u64,
}

struct ConfirmState {
    acknowledged: bool,
}

#[derive(Default, Clone, Copy)]
struct Totals {
    files: u64,
    bytes: u64,
    sel_files: u64,
    sel_bytes: u64,
}

/// Where the "is there a newer Sweepline?" check stands.
enum UpdateState {
    Idle,
    Checking { rx: Receiver<Result<Option<Release>, String>>, manual: bool },
    UpToDate,
    Available(Release),
    Downloading { rx: Receiver<Result<PathBuf, String>>, release: Release },
    Failed(String),
}

pub struct CleanerApp {
    categories: Vec<Category>,
    enabled: Vec<bool>,
    results: Vec<Option<CategoryScan>>,
    live: Vec<(u64, u64)>,
    policy: Arc<SafetyPolicy>,

    view: View,
    filter_cat: Option<usize>,
    search: String,
    sort: SortCol,
    sort_desc: bool,
    rows: Vec<(u32, u32)>,
    rows_dirty: bool,

    scan: Option<ScanJob>,
    clean: Option<CleanJob>,
    last_scan: Option<(chrono::DateTime<chrono::Local>, Duration)>,

    min_age_hours: u32,
    mode: DeleteMode,

    confirm: Option<ConfirmState>,
    report_popup: Option<CleanReport>,
    /// Saved cleanups, newest first (persisted in history.json).
    history: Vec<HistoryEntry>,
    history_store: HistoryStore,
    confirm_clear_history: bool,

    /// Saved in settings.json whenever any of these change.
    settings_store: SettingsStore,
    saved_settings: Settings,
    excluded: Vec<String>,
    exclusion_input: String,
    exclusion_error: Option<String>,
    check_for_updates: bool,

    update: UpdateState,
    update_error: Option<String>,
    update_banner_dismissed: bool,
    confirm_reset: bool,
    show_protected: bool,

    log: LogBook,
    console_open: bool,
    autoscan: bool,
}

impl CleanerApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let categories = categories::discover();
        let mut log = LogBook::default();
        let settings_store = SettingsStore::default_location();
        let settings = settings_store.load().unwrap_or_else(|e| {
            log.push(Level::Warn, e);
            Settings::default()
        });
        let enabled: Vec<bool> = categories
            .iter()
            .map(|c| c.available() && settings.categories.get(c.name).copied().unwrap_or(c.default_enabled))
            .collect();
        let n = categories.len();
        if !settings.excluded_folders.is_empty() {
            log.push(Level::Info, format!("{} excluded folder(s) will be skipped.", settings.excluded_folders.len()));
        }
        let available = categories.iter().filter(|c| c.available()).count();
        log.push(
            Level::Info,
            format!("Sweepline started. {available} of {n} cleanup categories found on this PC."),
        );
        log.push(
            Level::Info,
            "Safety: protected folders are locked, links/junctions are never followed, files are re-verified before removal.",
        );
        let history_store = HistoryStore::default_location();
        let history = match history_store.load() {
            Ok(h) => {
                if !h.is_empty() {
                    log.push(Level::Info, format!("Loaded {} past cleanups from {}.", h.len(), history_store.path().display()));
                }
                h
            }
            Err(e) => {
                log.push(Level::Warn, e);
                Vec::new()
            }
        };
        let mut app = Self {
            categories,
            enabled,
            results: (0..n).map(|_| None).collect(),
            live: vec![(0, 0); n],
            policy: Arc::new(SafetyPolicy::from_env().with_exclusions(&settings.excluded_folders)),
            view: if std::env::args().any(|a| a == "--settings") {
                View::Settings
            } else if std::env::args().any(|a| a == "--history") {
                View::History
            } else {
                View::Overview
            },
            filter_cat: None,
            search: String::new(),
            sort: SortCol::Size,
            sort_desc: true,
            rows: Vec::new(),
            rows_dirty: true,
            scan: None,
            clean: None,
            last_scan: None,
            min_age_hours: settings.min_age_hours,
            mode: if settings.delete_permanently { DeleteMode::Permanent } else { DeleteMode::RecycleBin },
            confirm: None,
            report_popup: None,
            history,
            history_store,
            confirm_clear_history: false,
            settings_store,
            excluded: settings.excluded_folders.clone(),
            exclusion_input: String::new(),
            exclusion_error: None,
            check_for_updates: settings.check_for_updates,
            saved_settings: settings,
            update: UpdateState::Idle,
            update_error: None,
            update_banner_dismissed: false,
            confirm_reset: false,
            show_protected: false,
            log,
            console_open: false,
            autoscan: std::env::args().any(|a| a == "--scan"),
        };
        if app.check_for_updates && std::env::var_os("SWEEPLINE_NO_UPDATE_CHECK").is_none() {
            app.start_update_check(&cc.egui_ctx, false);
        }
        app
    }

    // ------------------------------------------------------------- settings

    fn current_settings(&self) -> Settings {
        // Keep remembered choices for categories that are not on this PC now.
        let mut categories = self.saved_settings.categories.clone();
        for (i, c) in self.categories.iter().enumerate() {
            if c.available() {
                categories.insert(c.name.to_string(), self.enabled[i]);
            }
        }
        Settings {
            delete_permanently: self.mode == DeleteMode::Permanent,
            min_age_hours: self.min_age_hours,
            categories,
            excluded_folders: self.excluded.clone(),
            check_for_updates: self.check_for_updates,
        }
    }

    /// Save settings.json when anything changed since the last save.
    fn persist_settings(&mut self) {
        let current = self.current_settings();
        if current != self.saved_settings {
            if let Err(e) = self.settings_store.save(&current) {
                self.log.push(Level::Warn, e);
            }
            self.saved_settings = current;
        }
    }

    /// Replace the excluded folders: rebuild the safety policy and drop
    /// scan results that are now inside an excluded folder.
    fn set_exclusions(&mut self, list: Vec<String>) {
        self.excluded = list;
        self.policy = Arc::new(SafetyPolicy::from_env().with_exclusions(&self.excluded));
        let (mut files, mut bytes) = (0u64, 0u64);
        for r in self.results.iter_mut().flatten() {
            let roots = &r.roots;
            let policy = &self.policy;
            r.entries.retain(|e| {
                let keep = policy.check_file(&e.path, &roots[e.root as usize]).is_ok();
                if !keep {
                    files += 1;
                    bytes += e.size;
                }
                keep
            });
        }
        if files > 0 {
            self.log.push(
                Level::Info,
                format!("{} files ({}) left out of the scan results: they are in an excluded folder.", format_count(files), format_bytes(bytes)),
            );
        }
        self.rows_dirty = true;
    }

    fn add_exclusion(&mut self, raw: &str) -> Result<String, String> {
        let text = raw.trim().trim_matches('"').trim();
        if text.is_empty() {
            return Err("Type or paste a folder path first.".into());
        }
        let path = Path::new(text);
        if !path.is_absolute() {
            return Err(r"Use a full path, for example C:\Users\you\AppData\Local\MyApp\Cache".into());
        }
        if !path.is_dir() {
            return Err("That folder does not exist.".into());
        }
        let key = normalize(path);
        if self.excluded.iter().any(|x| normalize(Path::new(x)) == key) {
            return Err("That folder is already excluded.".into());
        }
        let mut list = self.excluded.clone();
        list.push(text.to_string());
        self.set_exclusions(list);
        self.log.push(Level::Info, format!("Excluded folder added: {text}"));
        Ok(text.to_string())
    }

    fn remove_exclusion(&mut self, index: usize) {
        if index < self.excluded.len() {
            let mut list = self.excluded.clone();
            let removed = list.remove(index);
            self.set_exclusions(list);
            self.log.push(Level::Info, format!("Excluded folder removed: {removed}. Scan again to include its files."));
        }
    }

    // -------------------------------------------------------------- updates

    fn start_update_check(&mut self, ctx: &egui::Context, manual: bool) {
        let repaint = ctx.clone();
        let rx = updater::spawn_check(env!("CARGO_PKG_VERSION"), Arc::new(move || repaint.request_repaint()));
        self.update_error = None;
        self.update = UpdateState::Checking { rx, manual };
    }

    fn start_update_download(&mut self, ctx: &egui::Context, release: Release) {
        let repaint = ctx.clone();
        self.log.push(Level::Info, format!("Downloading {} from GitHub...", release.setup_name));
        let rx = updater::spawn_download(release.clone(), Arc::new(move || repaint.request_repaint()));
        self.update_error = None;
        self.update = UpdateState::Downloading { rx, release };
    }

    fn poll_update(&mut self, ctx: &egui::Context) {
        use std::sync::mpsc::TryRecvError;
        match std::mem::replace(&mut self.update, UpdateState::Idle) {
            UpdateState::Checking { rx, manual } => match rx.try_recv() {
                Err(TryRecvError::Empty) => self.update = UpdateState::Checking { rx, manual },
                Ok(Ok(Some(release))) => {
                    self.log.push(
                        Level::Info,
                        format!("Sweepline {} is available (you have {}).", release.version, env!("CARGO_PKG_VERSION")),
                    );
                    self.update_banner_dismissed = false;
                    self.update = UpdateState::Available(release);
                }
                Ok(Ok(None)) => {
                    if manual {
                        self.log.push(Level::Info, "Sweepline is up to date.");
                    }
                    self.update = UpdateState::UpToDate;
                }
                Ok(Err(e)) => {
                    self.log.push(Level::Warn, format!("Update check failed: {e}"));
                    self.update = if manual { UpdateState::Failed(e) } else { UpdateState::Idle };
                }
                Err(TryRecvError::Disconnected) => self.update = UpdateState::Failed("the update check stopped".into()),
            },
            UpdateState::Downloading { rx, release } => match rx.try_recv() {
                Err(TryRecvError::Empty) => self.update = UpdateState::Downloading { rx, release },
                Ok(Ok(path)) => self.launch_installer(ctx, &path, release),
                Ok(Err(e)) => {
                    self.log.push(Level::Warn, format!("Update download failed: {e}"));
                    self.update_error = Some(e);
                    self.update = UpdateState::Available(release);
                }
                Err(TryRecvError::Disconnected) => {
                    self.update_error = Some("the download stopped".into());
                    self.update = UpdateState::Available(release);
                }
            },
            other => self.update = other,
        }
    }

    /// Start the verified installer and close, so the app's files are free.
    fn launch_installer(&mut self, ctx: &egui::Context, path: &Path, release: Release) {
        match std::process::Command::new(path).spawn() {
            Ok(_) => {
                self.log.push(Level::Info, format!("Started {}. Closing Sweepline so it can be updated.", release.setup_name));
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(e) => {
                let msg = format!("could not start the installer ({e}); it was saved to {}", path.display());
                self.log.push(Level::Warn, msg.clone());
                self.update_error = Some(msg);
                self.update = UpdateState::Available(release);
            }
        }
    }

    fn update_banner(&mut self, ui: &mut egui::Ui) {
        let (release, downloading) = match &self.update {
            UpdateState::Available(r) if !self.update_banner_dismissed => (r.clone(), false),
            UpdateState::Downloading { release, .. } => (release.clone(), true),
            _ => return,
        };
        let busy = self.busy();
        let (mut start, mut dismiss) = (false, false);
        let error = self.update_error.clone();
        Frame::new()
            .fill(ACCENT.gamma_multiply(0.13))
            .inner_margin(Margin { left: 20, right: 14, top: 7, bottom: 7 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("⬆").size(15.0).color(ACCENT));
                    ui.label(RichText::new(format!("Sweepline {} is available", release.version)).strong().color(TEXT));
                    ui.label(RichText::new(format!("You have {}.", env!("CARGO_PKG_VERSION"))).size(12.5).color(TEXT_DIM));
                    if let Some(e) = &error {
                        ui.add(egui::Label::new(RichText::new(format!("Update failed: {e}")).size(12.5).color(DANGER)).truncate());
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if downloading {
                            ui.label(RichText::new("Downloading the installer…").size(12.5).color(TEXT_DIM));
                            ui.spinner();
                        } else {
                            if widgets::small_button(ui, "Later").on_hover_text("Hide until Sweepline starts again").clicked() {
                                dismiss = true;
                            }
                            ui.add_space(6.0);
                            ui.hyperlink_to(RichText::new("What's new").size(12.5), &release.page_url);
                            ui.add_space(8.0);
                            let hint = if busy {
                                "Wait for the scan or cleanup to finish.".to_string()
                            } else {
                                format!("Downloads {} from GitHub, closes Sweepline and opens the installer.", release.setup_name)
                            };
                            if widgets::primary_button(ui, "Update now", !busy).on_hover_text(hint).clicked() {
                                start = true;
                            }
                        }
                    });
                });
            });
        ui.add(egui::Separator::default().spacing(0.0));
        if dismiss {
            self.update_banner_dismissed = true;
        }
        if start {
            let ctx = ui.ctx().clone();
            self.start_update_download(&ctx, release);
        }
    }

    fn busy(&self) -> bool {
        self.scan.is_some() || self.clean.is_some()
    }

    fn has_results(&self) -> bool {
        self.results.iter().any(|r| r.is_some())
    }

    fn totals(&self) -> Totals {
        let mut t = Totals::default();
        for r in self.results.iter().flatten() {
            for e in &r.entries {
                t.files += 1;
                t.bytes += e.size;
                if e.selected {
                    t.sel_files += 1;
                    t.sel_bytes += e.size;
                }
            }
        }
        t
    }

    fn category_bytes(&self, i: usize) -> (u64, u64) {
        match &self.results[i] {
            Some(r) => (r.entries.len() as u64, r.total_bytes()),
            None => self.live[i],
        }
    }

    // ------------------------------------------------------------------ jobs

    fn start_scan(&mut self, ctx: &egui::Context) {
        let jobs: Vec<(usize, Category)> = self
            .categories
            .iter()
            .enumerate()
            .filter(|(i, c)| self.enabled[*i] && c.available())
            .map(|(i, c)| (i, c.clone()))
            .collect();
        if jobs.is_empty() {
            self.log.push(Level::Warn, "Nothing to scan: enable at least one category in the sidebar.");
            return;
        }
        let n = self.categories.len();
        self.results = (0..n).map(|_| None).collect();
        self.live = vec![(0, 0); n];
        self.rows_dirty = true;
        let cancel = Arc::new(AtomicBool::new(false));
        let repaint = ctx.clone();
        let notify: Notify = Arc::new(move || repaint.request_repaint());
        self.log.push(
            Level::Info,
            format!(
                "Scan started: {} categories, skipping files changed in the last {} h.",
                jobs.len(),
                self.min_age_hours
            ),
        );
        let cats_total = jobs.len();
        let rx = scanner::spawn_scan(
            jobs,
            self.policy.clone(),
            Duration::from_secs(self.min_age_hours as u64 * 3600),
            cancel.clone(),
            notify,
        );
        self.scan = Some(ScanJob {
            rx,
            cancel,
            current: String::new(),
            cats_total,
            cats_done: 0,
        });
    }

    fn start_clean(&mut self, ctx: &egui::Context) {
        let mut items = Vec::new();
        for (ci, r) in self.results.iter().enumerate() {
            let Some(r) = r else { continue };
            for (ei, e) in r.entries.iter().enumerate() {
                if e.selected {
                    items.push(CleanItem {
                        cat: ci,
                        idx: ei,
                        path: e.path.clone(),
                        root: r.roots[e.root as usize].clone(),
                        size: e.size,
                        modified: e.modified,
                    });
                }
            }
        }
        if items.is_empty() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let repaint = ctx.clone();
        let notify: Notify = Arc::new(move || repaint.request_repaint());
        let total = items.len();
        self.log.push(
            Level::Info,
            format!("Cleanup started: {} files, mode: {}.", format_count(total as u64), self.mode.label()),
        );
        let rx = cleaner::spawn_clean(items, self.policy.clone(), self.mode, cancel.clone(), notify);
        self.clean = Some(CleanJob {
            rx,
            cancel,
            done: 0,
            total,
            bytes: 0,
        });
    }

    fn poll_jobs(&mut self) {
        if let Some(job) = &mut self.scan {
            let mut finished = None;
            while let Ok(msg) = job.rx.try_recv() {
                match msg {
                    ScanMsg::Progress { cat, files, bytes, current } => {
                        self.live[cat] = (files, bytes);
                        if !current.is_empty() {
                            job.current = current;
                        }
                    }
                    ScanMsg::CategoryDone { cat, scan } => {
                        let name = self.categories[cat].name;
                        let mut msg = format!(
                            "{name}: {} files, {}",
                            format_count(scan.entries.len() as u64),
                            format_bytes(scan.total_bytes())
                        );
                        if scan.skipped_recent > 0 {
                            msg += &format!(" · {} recent skipped", format_count(scan.skipped_recent));
                        }
                        if scan.skipped_errors > 0 {
                            msg += &format!(" · {} inaccessible", format_count(scan.skipped_errors));
                        }
                        if scan.skipped_protected > 0 {
                            msg += &format!(" · {} protected", format_count(scan.skipped_protected));
                        }
                        self.log.push(Level::Info, msg);
                        self.results[cat] = Some(scan);
                        job.cats_done += 1;
                        self.rows_dirty = true;
                    }
                    ScanMsg::Log(level, m) => self.log.push(level, m),
                    ScanMsg::Finished { elapsed, cancelled } => finished = Some((elapsed, cancelled)),
                }
            }
            if let Some((elapsed, cancelled)) = finished {
                self.scan = None;
                self.last_scan = Some((chrono::Local::now(), elapsed));
                let t = self.totals();
                if cancelled {
                    self.log.push(Level::Warn, "Scan cancelled. Partial results are shown.");
                } else {
                    self.log.push(
                        Level::Success,
                        format!(
                            "Scan complete in {:.1}s: {} files, {} recoverable.",
                            elapsed.as_secs_f32(),
                            format_count(t.files),
                            format_bytes(t.bytes)
                        ),
                    );
                }
                self.rows_dirty = true;
            }
        }

        if let Some(job) = &mut self.clean {
            let mut finished = None;
            while let Ok(msg) = job.rx.try_recv() {
                match msg {
                    CleanMsg::Progress { done, total, bytes } => {
                        job.done = done;
                        job.total = total;
                        job.bytes = bytes;
                    }
                    CleanMsg::Finished(report) => finished = Some(report),
                }
            }
            if let Some(report) = finished {
                self.clean = None;
                self.apply_report(&report);
                self.history.insert(0, HistoryEntry::from_report(&report));
                self.history.truncate(history::MAX_ENTRIES);
                self.save_history();
                self.report_popup = Some(report);
            }
        }
    }

    fn save_history(&mut self) {
        if let Err(e) = self.history_store.save(&self.history) {
            self.log.push(Level::Warn, e);
        }
    }

    fn apply_report(&mut self, report: &CleanReport) {
        let n = self.categories.len();
        let mut removed: Vec<HashSet<usize>> = vec![HashSet::new(); n];
        for &(c, i) in &report.removed {
            removed[c].insert(i);
        }
        for (c, set) in removed.iter().enumerate() {
            if set.is_empty() {
                continue;
            }
            if let Some(r) = &mut self.results[c] {
                let mut i = 0;
                r.entries.retain(|_| {
                    let keep = !set.contains(&i);
                    i += 1;
                    keep
                });
            }
        }
        self.rows_dirty = true;
        let verb = match report.mode {
            DeleteMode::RecycleBin => "moved to the Recycle Bin",
            DeleteMode::Permanent => "deleted",
        };
        self.log.push(
            Level::Success,
            format!(
                "Cleanup finished: {} files {verb} ({}), {} empty folders removed.",
                format_count(report.removed_files() as u64),
                format_bytes(report.bytes),
                report.dirs_removed
            ),
        );
        if report.skipped_changed > 0 {
            self.log.push(
                Level::Warn,
                format!("{} files skipped because they changed since the scan.", report.skipped_changed),
            );
        }
        if report.skipped_safety > 0 {
            self.log.push(
                Level::Warn,
                format!("{} files blocked by safety checks.", report.skipped_safety),
            );
        }
        if report.failed > 0 {
            self.log.push(
                Level::Error,
                format!("{} files could not be removed (in use or access denied).", report.failed),
            );
        }
        for (path, why) in report.failures.iter().take(50) {
            self.log.push(Level::Error, format!("{path}: {why}"));
        }
        if report.cancelled {
            self.log.push(Level::Warn, "Cleanup was cancelled before all files were processed.");
        }
    }

    fn rebuild_rows(&mut self) {
        self.rows_dirty = false;
        let query = self.search.trim().to_lowercase();
        let mut rows = Vec::new();
        for (ci, r) in self.results.iter().enumerate() {
            if self.filter_cat.is_some_and(|f| f != ci) {
                continue;
            }
            let Some(r) = r else { continue };
            for (ei, e) in r.entries.iter().enumerate() {
                if query.is_empty() || e.display.to_lowercase().contains(&query) {
                    rows.push((ci as u32, ei as u32));
                }
            }
        }
        let results = &self.results;
        let get = |&(c, e): &(u32, u32)| &results[c as usize].as_ref().unwrap().entries[e as usize];
        match self.sort {
            SortCol::Size => rows.sort_by_key(|r| get(r).size),
            SortCol::Name => rows.sort_by_cached_key(|r| get(r).file_name().to_lowercase()),
            SortCol::Category => rows.sort_by_key(|r| (r.0, std::cmp::Reverse(get(r).size))),
            SortCol::Modified => rows.sort_by_key(|r| get(r).modified),
        }
        if self.sort_desc {
            rows.reverse();
        }
        self.rows = rows;
    }

    fn set_category_selected(&mut self, i: usize, selected: bool) {
        if let Some(r) = &mut self.results[i] {
            for e in &mut r.entries {
                e.selected = selected;
            }
        }
    }

    // -------------------------------------------------------------- layout

    /// Custom title bar (replaces the Windows one): logo and name on the
    /// left, global search in the middle, mode badge, settings and the
    /// window buttons on the right. Empty space drags the window and a
    /// double-click maximizes/restores it.
    fn header(&mut self, ctx: &egui::Context) {
        const H: f32 = 46.0;
        egui::TopBottomPanel::top("header")
            .exact_height(H)
            .frame(Frame::new().fill(PANEL).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| {
                let bar = ui.max_rect();
                let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));

                // Registered first so every widget drawn on top takes priority.
                let drag = ui.interact(bar, egui::Id::new("title_bar_drag"), Sense::click_and_drag());
                let near_top_edge = ctx
                    .input(|i| i.pointer.press_origin())
                    .is_some_and(|p| p.y <= bar.top() + RESIZE_MARGIN);
                if drag.double_clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                } else if drag.drag_started_by(egui::PointerButton::Primary) && (maximized || !near_top_edge) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }

                // Left: logo + product name.
                let mut left = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(bar.shrink2(egui::vec2(16.0, 0.0)))
                        .layout(Layout::left_to_right(Align::Center)),
                );
                let (logo_rect, _) = left.allocate_exact_size(egui::vec2(24.0, 24.0), Sense::hover());
                logo::paint(left.painter(), logo_rect);
                left.add_space(4.0);
                left.add(
                    egui::Label::new(RichText::new("Sweepline").size(14.5).strong().color(TEXT)).selectable(false),
                );

                // Centre: search, centred on the whole window like a command bar.
                let search_w = 440.0_f32.min(bar.width() * 0.36);
                let search_rect = egui::Rect::from_center_size(bar.center(), egui::vec2(search_w, 30.0));
                let mut mid = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(search_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                );
                Frame::new()
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(10, 0))
                    .show(&mut mid, |ui| {
                        ui.set_width(search_w - 22.0);
                        ui.set_height(28.0);
                        ui.horizontal_centered(|ui| {
                            ui.label(RichText::new("🔍").color(TEXT_FAINT).size(12.0));
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.search)
                                    .hint_text("Search scanned files and folders")
                                    .frame(false)
                                    .desired_width(f32::INFINITY),
                            );
                            if resp.changed() {
                                self.rows_dirty = true;
                                if self.view != View::Results && !self.search.is_empty() {
                                    self.view = View::Results;
                                }
                            }
                        });
                    });

                // Right: window buttons flush with the edge, then app actions.
                let mut right = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(bar)
                        .layout(Layout::right_to_left(Align::Center)),
                );
                right.spacing_mut().item_spacing.x = 0.0;
                if widgets::window_button(&mut right, widgets::WindowButton::Close, H)
                    .on_hover_text("Close")
                    .clicked()
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                let (kind, tip) = if maximized {
                    (widgets::WindowButton::Restore, "Restore")
                } else {
                    (widgets::WindowButton::Maximize, "Maximize")
                };
                if widgets::window_button(&mut right, kind, H).on_hover_text(tip).clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }
                if widgets::window_button(&mut right, widgets::WindowButton::Minimize, H)
                    .on_hover_text("Minimize")
                    .clicked()
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
                right.add_space(10.0);
                right.spacing_mut().item_spacing.x = 10.0;
                if right
                    .add(egui::Button::new(RichText::new("⚙").size(15.0).color(TEXT_DIM)).frame(false))
                    .on_hover_text("Settings")
                    .clicked()
                {
                    self.view = View::Settings;
                }
                let (text, color) = match self.mode {
                    DeleteMode::RecycleBin => ("RECYCLE BIN MODE", SUCCESS),
                    DeleteMode::Permanent => ("PERMANENT MODE", DANGER),
                };
                widgets::badge(&mut right, text, color)
                    .on_hover_text("How selected files are removed. Change it in Settings.");
            });
    }

    /// Borderless windows have no native resize border, so provide one:
    /// hovering the outer few pixels shows a resize cursor and pressing
    /// there hands the resize over to Windows.
    fn resize_edges(&self, ctx: &egui::Context) {
        use egui::viewport::ResizeDirection as Dir;
        use egui::CursorIcon as Cur;
        if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            return;
        }
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        let r = ctx.screen_rect();
        let (l, rt, t, b) = (
            pos.x <= r.left() + RESIZE_MARGIN,
            pos.x >= r.right() - RESIZE_MARGIN,
            pos.y <= r.top() + RESIZE_MARGIN,
            pos.y >= r.bottom() - RESIZE_MARGIN,
        );
        let hit = match (l, rt, t, b) {
            (true, _, true, _) => Some((Dir::NorthWest, Cur::ResizeNwSe)),
            (_, true, true, _) => Some((Dir::NorthEast, Cur::ResizeNeSw)),
            (true, _, _, true) => Some((Dir::SouthWest, Cur::ResizeNeSw)),
            (_, true, _, true) => Some((Dir::SouthEast, Cur::ResizeNwSe)),
            (true, _, _, _) => Some((Dir::West, Cur::ResizeHorizontal)),
            (_, true, _, _) => Some((Dir::East, Cur::ResizeHorizontal)),
            (_, _, true, _) => Some((Dir::North, Cur::ResizeVertical)),
            (_, _, _, true) => Some((Dir::South, Cur::ResizeVertical)),
            _ => None,
        };
        if let Some((dir, cursor)) = hit {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
            }
        }
    }

    /// Thin outline so the borderless window stands out from what is behind it.
    fn window_outline(&self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            return;
        }
        ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("window_outline")))
            .rect_stroke(
                ctx.screen_rect(),
                CornerRadius::ZERO,
                Stroke::new(1.0_f32, BORDER_STRONG),
                egui::StrokeKind::Inside,
            );
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("categories")
            .default_width(300.0)
            .width_range(250.0..=440.0)
            .resizable(true)
            .frame(Frame::new().fill(PANEL).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| {
                Frame::new().inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Cleanup Categories").size(14.0).strong().color(TEXT));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let busy = self.busy();
                            ui.add_enabled_ui(!busy, |ui| {
                                if widgets::small_button(ui, "None").clicked() {
                                    for i in 0..self.categories.len() {
                                        self.enabled[i] = false;
                                        self.set_category_selected(i, false);
                                    }
                                }
                                if widgets::small_button(ui, "All").clicked() {
                                    for i in 0..self.categories.len() {
                                        if self.categories[i].available() {
                                            self.enabled[i] = true;
                                            self.set_category_selected(i, true);
                                        }
                                    }
                                }
                            });
                        });
                    });
                    let t = self.totals();
                    let sub = if self.has_results() {
                        format!("{} found · {} selected", format_bytes(t.bytes), format_bytes(t.sel_bytes))
                    } else {
                        let n = self.enabled.iter().filter(|e| **e).count();
                        format!("{n} categories will be scanned")
                    };
                    ui.label(RichText::new(sub).size(12.0).color(TEXT_DIM));
                });
                ui.add(egui::Separator::default().spacing(0.0));

                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.add_space(6.0);
                    for group in Group::ALL {
                        let idx: Vec<usize> = (0..self.categories.len())
                            .filter(|&i| self.categories[i].group == group)
                            .collect();
                        if idx.is_empty() {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            ui.add_space(14.0);
                            ui.label(RichText::new(group.label().to_uppercase()).size(10.5).strong().color(TEXT_FAINT));
                        });
                        for i in idx {
                            self.category_row(ui, i);
                        }
                        ui.add_space(8.0);
                    }
                });
            });
    }

    fn category_row(&mut self, ui: &mut egui::Ui, i: usize) {
        let cat = &self.categories[i];
        let available = cat.available();
        let busy = self.busy();
        let selected_filter = self.filter_cat == Some(i);
        let scanning_this = self.scan.is_some() && self.enabled[i] && self.results[i].is_none();

        let (rect, row_resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), Sense::click());
        if selected_filter {
            ui.painter().rect_filled(rect.shrink2(egui::vec2(6.0, 1.0)), CornerRadius::same(4), SURFACE_ACTIVE);
        } else if row_resp.hovered() {
            ui.painter().rect_filled(rect.shrink2(egui::vec2(6.0, 1.0)), CornerRadius::same(4), SURFACE_HOVER.gamma_multiply(0.7));
        }

        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(egui::vec2(14.0, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        let ui2 = &mut child;

        // Checkbox: before a scan it includes the category in the scan, after
        // a scan it selects/deselects all of its files.
        let (checked, indeterminate) = match &self.results[i] {
            Some(r) if !r.entries.is_empty() => {
                let (sel, _) = r.selected();
                (sel == r.entries.len(), sel > 0 && sel < r.entries.len())
            }
            _ => (self.enabled[i], false),
        };
        let mut value = checked;
        let cb = ui2.add_enabled(
            available && !busy,
            egui::Checkbox::without_text(&mut value).indeterminate(indeterminate),
        );
        if cb.changed() {
            let new_value = !checked;
            match &self.results[i] {
                Some(r) if !r.entries.is_empty() => self.set_category_selected(i, new_value),
                _ => self.enabled[i] = new_value,
            }
        }

        let cat = &self.categories[i];
        let dot = if available { category_color(i) } else { TEXT_FAINT };
        let (dr, _) = ui2.allocate_exact_size(egui::vec2(8.0, 8.0), Sense::hover());
        ui2.painter().circle_filled(dr.center(), 3.5, dot);

        let name_color = if available { TEXT } else { TEXT_FAINT };

        // Right column first, then the name fills (and truncates in) what is left.
        ui2.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !available {
                ui.label(RichText::new("not found").size(11.0).color(TEXT_FAINT));
            } else if scanning_this {
                ui.add(egui::Spinner::new().size(12.0));
                let (n, b) = self.live[i];
                if n > 0 {
                    ui.label(RichText::new(format_bytes(b)).size(12.0).color(TEXT_DIM));
                }
            } else if self.results[i].is_some() {
                let (_, b) = self.category_bytes(i);
                ui.label(RichText::new(format_bytes(b)).size(12.0).color(TEXT).monospace());
            } else if cat.needs_admin {
                widgets::badge(ui, "ADMIN", WARN);
            }
            ui.add_space(4.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(
                    egui::Label::new(RichText::new(cat.name).size(13.0).color(name_color))
                        .truncate()
                        .selectable(false),
                );
            });
        });

        let cat = &self.categories[i];
        let mut tip = format!("{}\n", cat.description);
        if cat.needs_admin {
            tip += "\nRequires running Sweepline as administrator.\n";
        }
        if available {
            tip += "\nLocations:\n";
            for p in categories::root_list(cat).iter().take(12) {
                tip += &format!("  {}\n", p.display());
            }
            if cat.roots.len() > 12 {
                tip += &format!("  ... and {} more\n", cat.roots.len() - 12);
            }
        }
        let row_resp = row_resp.on_hover_text(tip.trim_end());
        if row_resp.clicked() && self.results[i].is_some() {
            if self.filter_cat == Some(i) {
                self.filter_cat = None;
            } else {
                self.filter_cat = Some(i);
                self.view = View::Results;
            }
            self.rows_dirty = true;
        }
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status")
            .exact_height(28.0)
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(12, 0))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let (color, text) = if let Some(job) = &self.scan {
                        let files: u64 = self.live.iter().map(|l| l.0).sum();
                        (
                            INFO,
                            format!(
                                "Scanning… {} of {} categories · {} files",
                                job.cats_done,
                                job.cats_total,
                                format_count(files)
                            ),
                        )
                    } else if let Some(job) = &self.clean {
                        (
                            WARN,
                            format!(
                                "Cleaning… {} of {} files · {} removed",
                                format_count(job.done as u64),
                                format_count(job.total as u64),
                                format_bytes(job.bytes)
                            ),
                        )
                    } else {
                        (SUCCESS, "Ready".to_string())
                    };
                    let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.0, color);
                    ui.label(RichText::new(text).size(12.0).color(TEXT_DIM));

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if self.console_open { "▼ Console" } else { "▲ Console" };
                        let errors = self.log.entries.iter().filter(|e| e.level == Level::Error).count();
                        if widgets::small_button(ui, label).clicked() {
                            self.console_open = !self.console_open;
                        }
                        if errors > 0 {
                            widgets::badge(ui, &format!("{errors} ERRORS"), DANGER);
                        }
                        ui.separator();
                        let t = self.totals();
                        if self.has_results() {
                            ui.label(
                                RichText::new(format!(
                                    "Selected {} of {}",
                                    format_bytes(t.sel_bytes),
                                    format_bytes(t.bytes)
                                ))
                                .size(12.0)
                                .color(TEXT_DIM),
                            );
                        }
                    });
                });
            });
    }

    fn console(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("console")
            .resizable(true)
            .default_height(200.0)
            .height_range(100.0..=500.0)
            .frame(Frame::new().fill(Color32::from_rgb(0x17, 0x17, 0x17)).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| {
                Frame::new().inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Console").strong().color(TEXT));
                        ui.label(RichText::new(format!("{} entries", self.log.entries.len())).size(11.5).color(TEXT_FAINT));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::small_button(ui, "✖ Close").clicked() {
                                self.console_open = false;
                            }
                            if widgets::small_button(ui, "Clear").clicked() {
                                self.log.clear();
                            }
                        });
                    });
                });
                ui.add(egui::Separator::default().spacing(0.0));
                let row_h = 18.0;
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show_rows(ui, row_h, self.log.entries.len(), |ui, range| {
                        for e in &self.log.entries[range] {
                            let (tag, color) = match e.level {
                                Level::Info => ("INFO ", INFO),
                                Level::Success => ("OK   ", SUCCESS),
                                Level::Warn => ("WARN ", WARN),
                                Level::Error => ("ERROR", DANGER),
                            };
                            ui.horizontal(|ui| {
                                ui.add_space(12.0);
                                ui.label(RichText::new(&e.time).monospace().color(TEXT_FAINT));
                                ui.label(RichText::new(tag).monospace().color(color));
                                ui.add(egui::Label::new(RichText::new(&e.message).monospace().color(TEXT)).truncate());
                            });
                        }
                    });
            });
    }

    // ------------------------------------------------------------ workspace

    fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::ZERO, PANEL);
        ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0_f32, BORDER));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
        child.spacing_mut().item_spacing.x = 0.0;
        for view in View::ALL {
            if widgets::tab(&mut child, view.icon(), view.label(), self.view == view).clicked() {
                self.view = view;
            }
        }
    }

    fn request_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.totals();
        let busy = self.busy();
        let enabled_count = self.enabled.iter().filter(|e| **e).count();
        let locations: usize = self
            .categories
            .iter()
            .enumerate()
            .filter(|(i, _)| self.enabled[*i])
            .map(|(_, c)| c.roots.len())
            .sum();

        ui.horizontal(|ui| {
            let buttons_w = 290.0;
            let field_w = (ui.available_width() - buttons_w).max(260.0);
            Frame::new()
                .fill(SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(0, 0))
                .show(ui, |ui| {
                    ui.set_width(field_w);
                    ui.set_height(34.0);
                    ui.horizontal_centered(|ui| {
                        // "Method" segment
                        let (r, _) = ui.allocate_exact_size(egui::vec2(78.0, 34.0), Sense::hover());
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            "SCAN",
                            egui::FontId::monospace(13.0),
                            ACCENT,
                        );
                        ui.painter().line_segment(
                            [r.right_top() + egui::vec2(0.0, 6.0), r.right_bottom() - egui::vec2(0.0, 6.0)],
                            Stroke::new(1.0_f32, BORDER_STRONG),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "sweep://this-pc/junk?categories={enabled_count}&locations={locations}&older_than={}h",
                                self.min_age_hours
                            ))
                            .monospace()
                            .color(TEXT),
                        );
                    });
                });

            if self.scan.is_some() {
                if widgets::secondary_button(ui, "Cancel", true).clicked() {
                    if let Some(job) = &self.scan {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                }
            } else if widgets::primary_button(ui, if self.has_results() { "Rescan" } else { "Scan" }, !busy && enabled_count > 0)
                .on_hover_text("Scan the enabled categories (read-only)")
                .clicked()
            {
                self.start_scan(ui.ctx());
            }

            if self.clean.is_some() {
                if widgets::secondary_button(ui, "Stop", true).clicked() {
                    if let Some(job) = &self.clean {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                }
            } else {
                let label = if t.sel_files > 0 {
                    format!("🗑 Clean {}", format_bytes(t.sel_bytes))
                } else {
                    "🗑 Clean".to_string()
                };
                if widgets::danger_button(ui, &label, !busy && t.sel_files > 0)
                    .on_hover_text("Remove all selected files (asks for confirmation first)")
                    .clicked()
                {
                    self.confirm = Some(ConfirmState { acknowledged: false });
                }
            }
        });

        // Progress line under the bar.
        if let Some(job) = &self.scan {
            ui.add_space(8.0);
            let frac = if job.cats_total == 0 { 0.0 } else { job.cats_done as f32 / job.cats_total as f32 };
            ui.add(egui::ProgressBar::new(frac).desired_height(4.0).fill(ACCENT).animate(true));
            ui.add(
                egui::Label::new(RichText::new(&job.current).size(11.5).color(TEXT_FAINT).monospace()).truncate(),
            );
        } else if let Some(job) = &self.clean {
            ui.add_space(8.0);
            let frac = if job.total == 0 { 0.0 } else { job.done as f32 / job.total as f32 };
            ui.add(egui::ProgressBar::new(frac).desired_height(4.0).fill(DANGER).animate(true));
        }
    }

    fn central(&mut self, ui: &mut egui::Ui) {
        self.tab_strip(ui);
        self.update_banner(ui);
        Frame::new().inner_margin(Margin { left: 20, right: 20, top: 14, bottom: 10 }).show(ui, |ui| {
            self.request_bar(ui);
        });
        ui.add(egui::Separator::default().spacing(0.0));
        Frame::new().inner_margin(Margin::same(20)).show(ui, |ui| match self.view {
            View::Overview => self.overview(ui),
            View::Results => self.results_view(ui),
            View::History => self.history_view(ui),
            View::Settings => self.settings_view(ui),
        });
    }

    fn overview(&mut self, ui: &mut egui::Ui) {
        if !self.has_results() && self.scan.is_none() {
            self.empty_state(ui);
            return;
        }
        let t = self.totals();
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.columns(4, |cols| {
                widgets::stat_card(&mut cols[0], "Recoverable space", &format_bytes(t.bytes), "found in junk & cache files", ACCENT);
                widgets::stat_card(&mut cols[1], "Files found", &format_count(t.files), "across all scanned categories", INFO);
                widgets::stat_card(
                    &mut cols[2],
                    "Selected",
                    &format_bytes(t.sel_bytes),
                    &format!("{} files will be cleaned", format_count(t.sel_files)),
                    SUCCESS,
                );
                let (last, sub) = match &self.last_scan {
                    Some((when, dur)) => (when.format("%H:%M").to_string(), format!("took {:.1}s", dur.as_secs_f32())),
                    None => ("…".into(), "scan in progress".into()),
                };
                widgets::stat_card(&mut cols[3], "Last scan", &last, &sub, WARN);
            });
            ui.add_space(14.0);

            widgets::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    widgets::section_title(ui, "Breakdown by category");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new("Click a row to inspect its files").size(12.0).color(TEXT_FAINT));
                    });
                });
                ui.add_space(8.0);
                let mut rows: Vec<(usize, u64, u64)> = (0..self.categories.len())
                    .filter(|&i| self.results[i].is_some() || self.live[i].0 > 0)
                    .map(|i| {
                        let (n, b) = self.category_bytes(i);
                        (i, n, b)
                    })
                    .collect();
                rows.sort_by_key(|r| std::cmp::Reverse(r.2));
                let max = rows.first().map(|r| r.2).unwrap_or(1).max(1);
                if rows.is_empty() {
                    ui.label(RichText::new("Waiting for first results…").color(TEXT_DIM));
                }
                for (i, n, b) in rows {
                    let resp = ui
                        .horizontal(|ui| {
                            let (dr, _) = ui.allocate_exact_size(egui::vec2(10.0, 18.0), Sense::hover());
                            ui.painter().circle_filled(dr.center(), 4.0, category_color(i));
                            widgets::fixed_label(ui, 230.0, RichText::new(self.categories[i].name).color(TEXT), false);
                            let bar_w = (ui.available_width() - 220.0).max(80.0);
                            widgets::bar(ui, b as f32 / max as f32, category_color(i), bar_w);
                            widgets::fixed_label(ui, 90.0, RichText::new(format_bytes(b)).monospace().color(TEXT), true);
                            widgets::fixed_label(
                                ui,
                                110.0,
                                RichText::new(format!("{} files", format_count(n))).size(12.0).color(TEXT_DIM),
                                true,
                            );
                        })
                        .response
                        .interact(Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() && self.results[i].is_some() {
                        self.filter_cat = Some(i);
                        self.view = View::Results;
                        self.rows_dirty = true;
                    }
                    ui.add_space(2.0);
                }
            });
            ui.add_space(14.0);
            self.safety_card(ui);
        });
    }

    fn safety_card(&self, ui: &mut egui::Ui) {
        widgets::card(ui, |ui| {
            ui.set_width(ui.available_width());
            widgets::section_title(ui, "🛡 Safety checks");
            ui.add_space(6.0);
            let mode_line = match self.mode {
                DeleteMode::RecycleBin => "Files are moved to the Recycle Bin, so they can be restored.".to_string(),
                DeleteMode::Permanent => "Permanent mode: files are deleted without the Recycle Bin.".to_string(),
            };
            let lines = [
                format!("Only known cache and temp locations are scanned; files changed in the last {} hours are skipped.", self.min_age_hours),
                format!("{} protected folders (System32, Program Files, Documents, Desktop, …) can never be touched.", self.policy.protected_paths().len()),
                if self.excluded.is_empty() {
                    "You can exclude your own folders in Settings › Excluded folders.".to_string()
                } else {
                    format!("{} folder(s) you excluded are never scanned or cleaned.", self.excluded.len())
                },
                "Symbolic links and junctions are never followed or deleted.".to_string(),
                "Every file is re-verified right before removal (location, size and date unchanged).".to_string(),
                mode_line,
            ];
            for line in lines {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("✔").color(SUCCESS));
                    ui.label(RichText::new(line).color(TEXT_DIM));
                });
            }
        });
    }

    fn empty_state(&mut self, ui: &mut egui::Ui) {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(72.0, 72.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 36.0, ACCENT.gamma_multiply(0.15));
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "🗑", egui::FontId::proportional(32.0), ACCENT);
                ui.add_space(12.0);
                ui.label(RichText::new("Find out how much space you can recover").size(22.0).strong().color(TEXT));
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Sweepline scans temp folders, browser and app caches, crash dumps and more. Nothing is deleted until you review and confirm.")
                        .color(TEXT_DIM),
                );
                ui.add_space(16.0);
                let enabled = self.enabled.iter().filter(|e| **e).count();
                if widgets::primary_button(ui, "  Start scan  ", enabled > 0 && !self.busy()).clicked() {
                    self.start_scan(ui.ctx());
                }
                ui.add_space(6.0);
                ui.label(RichText::new(format!("{enabled} categories enabled · choose them in the sidebar")).size(12.0).color(TEXT_FAINT));
            });
            ui.add_space(30.0);
            self.safety_card(ui);
        });
    }

    fn results_view(&mut self, ui: &mut egui::Ui) {
        if !self.has_results() {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                ui.label(RichText::new("No scan results yet").size(18.0).strong().color(TEXT));
                ui.label(RichText::new("Run a scan to see the files that can be cleaned.").color(TEXT_DIM));
            });
            return;
        }

        // Toolbar
        ui.horizontal(|ui| {
            let current = match self.filter_cat {
                Some(i) => self.categories[i].name.to_string(),
                None => "All categories".to_string(),
            };
            egui::ComboBox::from_id_salt("cat_filter")
                .selected_text(current)
                .width(240.0)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(self.filter_cat.is_none(), "All categories").clicked() {
                        self.filter_cat = None;
                        self.rows_dirty = true;
                    }
                    for i in 0..self.categories.len() {
                        if let Some(r) = &self.results[i] {
                            let text = format!("{}  ({})", self.categories[i].name, format_bytes(r.total_bytes()));
                            if ui.selectable_label(self.filter_cat == Some(i), text).clicked() {
                                self.filter_cat = Some(i);
                                self.rows_dirty = true;
                            }
                        }
                    }
                });
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Filter by name or path")
                    .desired_width(260.0),
            );
            if resp.changed() {
                self.rows_dirty = true;
            }
            if !self.search.is_empty() && widgets::small_button(ui, "✖").clicked() {
                self.search.clear();
                self.rows_dirty = true;
            }
            let busy = self.busy();
            ui.add_enabled_ui(!busy, |ui| {
                if ui.button("Select visible").clicked() {
                    self.set_visible_selected(true);
                }
                if ui.button("Deselect visible").clicked() {
                    self.set_visible_selected(false);
                }
            });
        });
        if self.rows_dirty {
            self.rebuild_rows();
        }
        let (vis_sel, vis_bytes) = self.rows.iter().fold((0u64, 0u64), |(n, b), &(c, e)| {
            let entry = &self.results[c as usize].as_ref().unwrap().entries[e as usize];
            (n + entry.selected as u64, b + entry.size)
        });
        ui.label(
            RichText::new(format!(
                "{} files shown ({}) · {} selected",
                format_count(self.rows.len() as u64),
                format_bytes(vis_bytes),
                format_count(vis_sel)
            ))
            .size(12.0)
            .color(TEXT_DIM),
        );
        ui.add_space(6.0);

        let busy = self.busy();
        let mut sort_click: Option<SortCol> = None;
        let sort = self.sort;
        let desc = self.sort_desc;
        let rows = &self.rows;
        let results = &mut self.results;
        let categories = &self.categories;
        let mut exclude_request: Option<String> = None;

        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(6))
            .show(ui, |ui| {
                let header_label = |ui: &mut egui::Ui, text: &str, col: Option<SortCol>, sort_click: &mut Option<SortCol>| {
                    let arrow = match col {
                        Some(c) if c == sort => if desc { " ⏷" } else { " ⏶" },
                        _ => "",
                    };
                    let resp = ui.add(
                        egui::Label::new(RichText::new(format!("{text}{arrow}")).size(12.0).strong().color(TEXT_DIM))
                            .sense(if col.is_some() { Sense::click() } else { Sense::hover() }),
                    );
                    if let Some(c) = col {
                        if resp.clicked() {
                            *sort_click = Some(c);
                        }
                    }
                };
                TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .auto_shrink([false, false])
                    .cell_layout(Layout::left_to_right(Align::Center))
                    .column(Column::exact(28.0))
                    .column(Column::initial(240.0).at_least(120.0).clip(true))
                    .column(Column::initial(170.0).at_least(90.0).clip(true))
                    .column(Column::remainder().at_least(160.0).clip(true))
                    .column(Column::exact(90.0))
                    .column(Column::exact(110.0))
                    .header(26.0, |mut h| {
                        h.col(|_| {});
                        h.col(|ui| header_label(ui, "FILE", Some(SortCol::Name), &mut sort_click));
                        h.col(|ui| header_label(ui, "CATEGORY", Some(SortCol::Category), &mut sort_click));
                        h.col(|ui| header_label(ui, "LOCATION", None, &mut sort_click));
                        h.col(|ui| header_label(ui, "SIZE", Some(SortCol::Size), &mut sort_click));
                        h.col(|ui| header_label(ui, "MODIFIED", Some(SortCol::Modified), &mut sort_click));
                    })
                    .body(|body| {
                        body.rows(26.0, rows.len(), |mut row| {
                            let (c, e) = rows[row.index()];
                            let c = c as usize;
                            let entry = &mut results[c].as_mut().unwrap().entries[e as usize];
                            row.col(|ui| {
                                ui.add_enabled(!busy, egui::Checkbox::without_text(&mut entry.selected));
                            });
                            row.col(|ui| {
                                let color = if entry.selected { TEXT } else { TEXT_FAINT };
                                ui.add(egui::Label::new(RichText::new(entry.file_name()).color(color)).truncate());
                            });
                            row.col(|ui| {
                                let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 3.5, category_color(c));
                                ui.add(egui::Label::new(RichText::new(categories[c].name).size(12.5).color(TEXT_DIM)).truncate());
                            });
                            row.col(|ui| {
                                let resp = ui.add(
                                    egui::Label::new(RichText::new(entry.folder()).size(12.5).color(TEXT_DIM).monospace())
                                        .truncate()
                                        .sense(Sense::click()),
                                );
                                let full = entry.display.clone();
                                let folder = entry.folder().to_string();
                                resp.on_hover_text(&full).context_menu(|ui| {
                                    if ui.button("📂 Open file location").clicked() {
                                        open_in_explorer(&full);
                                        ui.close_menu();
                                    }
                                    if ui.button("📋 Copy path").clicked() {
                                        ui.ctx().copy_text(full.clone());
                                        ui.close_menu();
                                    }
                                    ui.separator();
                                    if ui
                                        .add_enabled(!busy, egui::Button::new("🚫 Exclude this folder"))
                                        .on_hover_text(format!("Never scan or clean anything in {folder}"))
                                        .clicked()
                                    {
                                        exclude_request = Some(folder.clone());
                                        ui.close_menu();
                                    }
                                });
                            });
                            row.col(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(format_bytes(entry.size)).monospace().color(TEXT));
                                });
                            });
                            row.col(|ui| {
                                ui.label(RichText::new(format_age(entry.modified)).size(12.5).color(TEXT_DIM));
                            });
                        });
                    });
            });

        if let Some(col) = sort_click {
            if self.sort == col {
                self.sort_desc = !self.sort_desc;
            } else {
                self.sort = col;
                self.sort_desc = matches!(col, SortCol::Size | SortCol::Modified);
            }
            self.rows_dirty = true;
        }
        if let Some(folder) = exclude_request {
            if let Err(e) = self.add_exclusion(&folder) {
                self.log.push(Level::Warn, format!("Could not exclude {folder}: {e}"));
            }
        }
    }

    fn set_visible_selected(&mut self, selected: bool) {
        for &(c, e) in &self.rows {
            if let Some(r) = &mut self.results[c as usize] {
                r.entries[e as usize].selected = selected;
            }
        }
    }

    fn history_view(&mut self, ui: &mut egui::Ui) {
        if self.history.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                ui.label(RichText::new("No cleanups yet").size(18.0).strong().color(TEXT));
                ui.label(RichText::new("Every cleanup you run is listed here, and kept after you close Sweepline.").color(TEXT_DIM));
            });
            return;
        }
        let total: u64 = self.history.iter().map(|h| h.bytes).sum();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} recovered in {} cleanup{}",
                    format_bytes(total),
                    format_count(self.history.len() as u64),
                    if self.history.len() == 1 { "" } else { "s" }
                ))
                .size(16.0)
                .strong()
                .color(TEXT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.confirm_clear_history {
                    if widgets::secondary_button(ui, "Cancel", true).clicked() {
                        self.confirm_clear_history = false;
                    }
                    if widgets::danger_button(ui, "Clear", true).clicked() {
                        let n = self.history.len();
                        self.history.clear();
                        self.save_history();
                        self.confirm_clear_history = false;
                        self.log.push(Level::Info, format!("Cleared {n} history entries."));
                    }
                    ui.label(RichText::new("Clear the whole cleanup history? Cleaned files are not affected.").size(12.5).color(TEXT_DIM));
                } else if widgets::secondary_button(ui, "Clear history", true).clicked() {
                    self.confirm_clear_history = true;
                }
            });
        });
        ui.add_space(10.0);
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for h in &self.history {
                widgets::card(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (color, icon) = if h.failed == 0 && h.skipped_safety == 0 { (SUCCESS, "✔") } else { (WARN, "⚠") };
                        ui.label(RichText::new(icon).color(color).size(16.0));
                        ui.label(RichText::new(h.finished_local().format("%d %b %Y, %H:%M:%S").to_string()).strong().color(TEXT));
                        let mode = h.mode();
                        widgets::badge(ui, &mode.label().to_uppercase(), if mode == DeleteMode::Permanent { DANGER } else { SUCCESS });
                        if h.cancelled {
                            widgets::badge(ui, "STOPPED", WARN);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(format_bytes(h.bytes)).size(18.0).strong().color(ACCENT));
                        });
                    });
                    ui.label(
                        RichText::new(format!(
                            "{} of {} files removed · {} changed since scan · {} blocked by safety · {} failed · {} empty folders removed · {:.1}s",
                            format_count(h.removed as u64),
                            format_count(h.requested as u64),
                            h.skipped_changed,
                            h.skipped_safety,
                            h.failed,
                            h.dirs_removed,
                            h.elapsed_secs
                        ))
                        .size(12.5)
                        .color(TEXT_DIM),
                    );
                });
                ui.add_space(8.0);
            }
        });
    }

    fn settings_view(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy();
        let version = env!("CARGO_PKG_VERSION");
        let repo = env!("CARGO_PKG_REPOSITORY");
        let mut check_now = false;
        let mut update_now: Option<Release> = None;
        let mut add_exclusion = false;
        let mut browse = false;
        let mut remove_exclusion: Option<usize> = None;
        let mut open_data_folder = false;
        let mut reset = false;

        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Centred column, like a settings page in a desktop app.
            let width = ui.available_width().min(700.0);
            let pad = ((ui.available_width() - width) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(2.0);
                    ui.label(RichText::new("Settings").size(22.0).strong().color(TEXT));
                    ui.label(RichText::new("Changes are saved automatically.").size(12.5).color(TEXT_DIM));
                    ui.add_space(20.0);

                    // ---------------------------------------------- cleaning
                    widgets::group_label(ui, "Cleaning");
                    widgets::group(ui, |ui| {
                        widgets::setting_row(
                            ui,
                            "Deletion method",
                            "Recycle Bin lets you restore files. Space is freed when you empty it.",
                            260.0,
                            |ui| {
                                widgets::segmented(
                                    ui,
                                    &mut self.mode,
                                    &[(DeleteMode::RecycleBin, "Recycle Bin"), (DeleteMode::Permanent, "Delete permanently")],
                                    !busy,
                                );
                            },
                        );
                        if self.mode == DeleteMode::Permanent {
                            widgets::callout(ui, DANGER, "⚠", "Files are deleted straight away and cannot be recovered. Every cleanup still asks you to confirm.");
                            ui.add_space(14.0);
                        }
                        widgets::row_divider(ui);
                        widgets::setting_row(
                            ui,
                            "Skip recently used files",
                            "Files changed within this time are left alone, in case a program still needs them. Applies from the next scan.",
                            140.0,
                            |ui| {
                                ui.add_enabled_ui(!busy, |ui| age_combo(ui, &mut self.min_age_hours));
                            },
                        );
                        if self.min_age_hours == 0 {
                            widgets::callout(ui, WARN, "⚠", "Files that are in use right now may be listed. Locked files are skipped at cleanup time.");
                            ui.add_space(14.0);
                        }
                    });
                    ui.add_space(22.0);

                    // ---------------------------------------------- scanning
                    widgets::group_label(ui, "Scanning");
                    widgets::group(ui, |ui| {
                        ui.add_space(14.0);
                        widgets::row_title(ui, "Excluded folders");
                        widgets::row_desc(
                            ui,
                            "Sweepline never scans or cleans these folders. You can also right-click a file in Scan Results and choose Exclude this folder.",
                        );
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            // Room for Browse… and Add, plus the field's own 8 px side padding.
                            let field = (ui.available_width() - 216.0).max(140.0);
                            let resp = ui.add_enabled(
                                !busy,
                                egui::TextEdit::singleline(&mut self.exclusion_input)
                                    .hint_text(r"C:\Users\you\AppData\Local\MyApp\Cache")
                                    .font(egui::TextStyle::Monospace)
                                    .margin(Margin::symmetric(8, 8))
                                    .desired_width(field),
                            );
                            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if widgets::secondary_button(ui, "Browse…", !busy).on_hover_text("Choose a folder").clicked() {
                                browse = true;
                            }
                            if widgets::primary_button(ui, "Add", !busy && !self.exclusion_input.trim().is_empty()).clicked() || (enter && !busy) {
                                add_exclusion = true;
                            }
                        });
                        if let Some(e) = &self.exclusion_error {
                            ui.add_space(2.0);
                            ui.label(RichText::new(e).size(12.0).color(DANGER));
                        }
                        ui.add_space(10.0);
                        Frame::new()
                            .fill(BG)
                            .stroke(Stroke::new(1.0_f32, BORDER))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(12, 6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                if self.excluded.is_empty() {
                                    ui.add_space(8.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(RichText::new("No folders excluded").size(12.5).color(TEXT_FAINT));
                                    });
                                    ui.add_space(8.0);
                                }
                                let last = self.excluded.len().saturating_sub(1);
                                for (i, path) in self.excluded.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        widgets::icon(ui, widgets::Icon::Folder, TEXT_DIM);
                                        let w = (ui.available_width() - 80.0).max(60.0);
                                        widgets::fixed_label(ui, w, RichText::new(path).monospace().size(12.0).color(TEXT), false);
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if ui
                                                .add_enabled(!busy, egui::Button::new(RichText::new("Remove").size(12.0)).small())
                                                .on_hover_text("Scan this folder again from the next scan")
                                                .clicked()
                                            {
                                                remove_exclusion = Some(i);
                                            }
                                        });
                                    });
                                    if i != last {
                                        widgets::row_divider(ui);
                                    }
                                }
                            });
                        ui.add_space(14.0);
                        widgets::row_divider(ui);
                        ui.add_space(12.0);
                        let protected = self.policy.protected_paths().len();
                        ui.horizontal(|ui| {
                            widgets::icon(ui, widgets::Icon::Lock, TEXT_FAINT);
                            ui.label(
                                RichText::new(format!("{protected} protected folders (System32, Program Files, Documents, Desktop, …) are never touched."))
                                    .size(12.0)
                                    .color(TEXT_DIM),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let label = if self.show_protected { "Hide" } else { "Show" };
                                if widgets::link_button(ui, label).clicked() {
                                    self.show_protected = !self.show_protected;
                                }
                            });
                        });
                        if self.show_protected {
                            ui.add_space(4.0);
                            for p in self.policy.protected_paths() {
                                ui.label(RichText::new(p).monospace().size(11.5).color(TEXT_FAINT));
                            }
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            widgets::icon(ui, widgets::Icon::Shield, TEXT_FAINT);
                            ui.label(
                                RichText::new("Run Sweepline as administrator to also include Windows Update and Delivery Optimization caches.")
                                    .size(12.0)
                                    .color(TEXT_DIM),
                            );
                        });
                        ui.add_space(14.0);
                    });
                    ui.add_space(22.0);

                    // ----------------------------------------------- updates
                    widgets::group_label(ui, "Updates");
                    widgets::group(ui, |ui| {
                        let (dot, status) = match &self.update {
                            UpdateState::Idle => (TEXT_FAINT, "Not checked yet".to_string()),
                            UpdateState::Checking { .. } => (INFO, "Checking GitHub…".to_string()),
                            UpdateState::UpToDate => (SUCCESS, "You're on the latest version".to_string()),
                            UpdateState::Available(r) => (ACCENT, format!("Version {} is available", r.version)),
                            UpdateState::Downloading { .. } => (ACCENT, "Downloading the update…".to_string()),
                            UpdateState::Failed(e) => (WARN, format!("Could not check: {e}")),
                        };
                        let available = match &self.update {
                            UpdateState::Available(r) => Some(r.clone()),
                            _ => None,
                        };
                        let working = matches!(self.update, UpdateState::Checking { .. } | UpdateState::Downloading { .. });
                        widgets::setting_row_with(
                            ui,
                            230.0,
                            |ui| {
                                widgets::row_title(ui, &format!("Version {version}"));
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    if working {
                                        ui.add(egui::Spinner::new().size(11.0).color(dot));
                                    } else {
                                        widgets::status_dot(ui, dot);
                                    }
                                    ui.add(egui::Label::new(RichText::new(&status).size(12.0).color(if dot == TEXT_FAINT { TEXT_DIM } else { dot })).truncate());
                                });
                            },
                            |ui| {
                                if let Some(r) = &available {
                                    if widgets::primary_button(ui, "Update now", !busy)
                                        .on_hover_text(format!("Downloads {} from GitHub, closes Sweepline and opens the installer.", r.setup_name))
                                        .clicked()
                                    {
                                        update_now = Some(r.clone());
                                    }
                                    ui.add_space(6.0);
                                    ui.hyperlink_to(RichText::new("What's new").size(12.5).color(ACCENT), &r.page_url);
                                } else {
                                    if widgets::secondary_button(ui, "Check now", !working).clicked() {
                                        check_now = true;
                                    }
                                    ui.add_space(6.0);
                                    ui.hyperlink_to(RichText::new("Release notes").size(12.5).color(ACCENT), format!("{repo}/releases/tag/v{version}"));
                                }
                            },
                        );
                        widgets::row_divider(ui);
                        widgets::setting_row(
                            ui,
                            "Check for updates when Sweepline starts",
                            "One anonymous request to GitHub. Nothing about you or this PC is sent.",
                            60.0,
                            |ui| {
                                widgets::toggle(ui, &mut self.check_for_updates);
                            },
                        );
                    });
                    ui.add_space(22.0);

                    // -------------------------------------------------- data
                    widgets::group_label(ui, "Data");
                    widgets::group(ui, |ui| {
                        let folder = self
                            .settings_store
                            .path()
                            .parent()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default();
                        widgets::setting_row_with(
                            ui,
                            130.0,
                            |ui| {
                                widgets::row_title(ui, "Settings and history");
                                ui.add(egui::Label::new(RichText::new(&folder).monospace().size(11.5).color(TEXT_DIM)).truncate());
                            },
                            |ui| {
                                if widgets::secondary_button(ui, "Open folder", true).clicked() {
                                    open_data_folder = true;
                                }
                            },
                        );
                        widgets::row_divider(ui);
                        widgets::setting_row(
                            ui,
                            "Restore default settings",
                            "Deletion method, skip time, ticked categories and update check go back to their defaults. Excluded folders and history are kept.",
                            190.0,
                            |ui| {
                                if self.confirm_reset {
                                    if widgets::danger_button(ui, "Reset", !busy).clicked() {
                                        reset = true;
                                    }
                                    if widgets::secondary_button(ui, "Cancel", true).clicked() {
                                        self.confirm_reset = false;
                                    }
                                } else if widgets::secondary_button(ui, "Reset…", !busy).clicked() {
                                    self.confirm_reset = true;
                                }
                            },
                        );
                    });
                    ui.add_space(26.0);
                    settings_footer(ui, version, repo);
                    ui.add_space(16.0);
                });
            });
        });

        let ctx = ui.ctx().clone();
        if check_now {
            self.start_update_check(&ctx, true);
        }
        if let Some(release) = update_now {
            self.start_update_download(&ctx, release);
        }
        if browse {
            if let Some(dir) = rfd::FileDialog::new().set_title("Choose a folder Sweepline should never scan or clean").pick_folder() {
                self.exclusion_input = dir.display().to_string();
                add_exclusion = true;
            }
        }
        if add_exclusion {
            let input = self.exclusion_input.clone();
            match self.add_exclusion(&input) {
                Ok(_) => {
                    self.exclusion_input.clear();
                    self.exclusion_error = None;
                }
                Err(e) => self.exclusion_error = Some(e),
            }
        }
        if let Some(i) = remove_exclusion {
            self.remove_exclusion(i);
        }
        if open_data_folder {
            if let Some(dir) = self.settings_store.path().parent() {
                let _ = std::fs::create_dir_all(dir);
                if let Err(e) = std::process::Command::new("explorer.exe").arg(dir).spawn() {
                    self.log.push(Level::Warn, format!("Could not open {}: {e}", dir.display()));
                }
            }
        }
        if reset {
            self.reset_settings();
        }
    }

    /// Back to default settings; excluded folders and history are kept.
    fn reset_settings(&mut self) {
        let defaults = Settings::default();
        self.mode = DeleteMode::RecycleBin;
        self.min_age_hours = defaults.min_age_hours;
        self.check_for_updates = defaults.check_for_updates;
        for (i, c) in self.categories.iter().enumerate() {
            self.enabled[i] = c.default_enabled && c.available();
        }
        // Forget remembered choices, also for categories not on this PC now.
        self.saved_settings.categories.clear();
        self.confirm_reset = false;
        self.log.push(Level::Info, "Settings restored to their defaults (excluded folders and history kept).");
    }

    // --------------------------------------------------------------- modals

    fn confirm_modal(&mut self, ctx: &egui::Context) {
        if self.confirm.is_none() {
            return;
        }
        let t = self.totals();
        let mut breakdown: Vec<(usize, usize, u64)> = self
            .results
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.as_ref().map(|r| (i, r.selected())))
            .filter(|(_, (n, _))| *n > 0)
            .map(|(i, (n, b))| (i, n, b))
            .collect();
        breakdown.sort_by_key(|r| std::cmp::Reverse(r.2));
        let names: Vec<&str> = self.categories.iter().map(|c| c.name).collect();
        let mode = self.mode;
        let state = self.confirm.as_mut().unwrap();
        let mut go = false;
        let mut cancel = false;

        let modal = egui::Modal::new(egui::Id::new("confirm_clean"))
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| {
                ui.set_width(500.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("⚠").size(20.0).color(if mode == DeleteMode::Permanent { DANGER } else { WARN }));
                    ui.label(RichText::new("Confirm cleanup").size(19.0).strong().color(TEXT));
                });
                ui.add_space(6.0);
                let verb = match mode {
                    DeleteMode::RecycleBin => "move to the Recycle Bin",
                    DeleteMode::Permanent => "permanently delete",
                };
                ui.label(
                    RichText::new(format!(
                        "You are about to {verb} {} files ({}).",
                        format_count(t.sel_files),
                        format_bytes(t.sel_bytes)
                    ))
                    .color(TEXT),
                );
                ui.add_space(10.0);

                Frame::new()
                    .fill(BG)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::Grid::new("confirm_grid").num_columns(3).spacing([16.0, 4.0]).show(ui, |ui| {
                            for (i, n, b) in breakdown.iter().take(8) {
                                ui.horizontal(|ui| {
                                    let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), Sense::hover());
                                    ui.painter().circle_filled(r.center(), 3.5, category_color(*i));
                                    ui.label(RichText::new(names[*i]).color(TEXT));
                                });
                                ui.label(RichText::new(format!("{} files", format_count(*n as u64))).size(12.0).color(TEXT_DIM));
                                ui.label(RichText::new(format_bytes(*b)).monospace().color(TEXT));
                                ui.end_row();
                            }
                            if breakdown.len() > 8 {
                                ui.label(RichText::new(format!("+ {} more categories", breakdown.len() - 8)).size(12.0).color(TEXT_DIM));
                                ui.end_row();
                            }
                        });
                    });
                ui.add_space(10.0);

                match mode {
                    DeleteMode::RecycleBin => widgets::callout(
                        ui,
                        INFO,
                        "ℹ",
                        "Files go to the Recycle Bin and can be restored. Disk space is freed once you empty it.",
                    ),
                    DeleteMode::Permanent => widgets::callout(
                        ui,
                        DANGER,
                        "⛔",
                        "Permanent mode: these files will be deleted immediately and cannot be recovered.",
                    ),
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Each file is checked again before removal. Files that are in use, changed since the scan, or inside a protected folder are skipped.")
                        .size(12.0)
                        .color(TEXT_DIM),
                );
                ui.add_space(10.0);
                ui.checkbox(&mut state.acknowledged, "I have reviewed the selected files");
                ui.add_space(14.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = match mode {
                        DeleteMode::RecycleBin => "Move to Recycle Bin",
                        DeleteMode::Permanent => "Delete permanently",
                    };
                    let btn = if mode == DeleteMode::Permanent {
                        widgets::danger_button(ui, label, state.acknowledged)
                    } else {
                        widgets::primary_button(ui, label, state.acknowledged)
                    };
                    if btn.clicked() {
                        go = true;
                    }
                    if widgets::secondary_button(ui, "Cancel", true).clicked() {
                        cancel = true;
                    }
                });
            });
        if modal.should_close() {
            cancel = true;
        }
        if go {
            self.confirm = None;
            self.start_clean(ctx);
        } else if cancel {
            self.confirm = None;
        }
    }

    fn report_modal(&mut self, ctx: &egui::Context) {
        let Some(report) = &self.report_popup else { return };
        let mut close = false;
        let mut show_console = false;
        let modal = egui::Modal::new(egui::Id::new("clean_report"))
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("✔").size(36.0).color(SUCCESS));
                    ui.label(RichText::new(if report.cancelled { "Cleanup stopped" } else { "Cleanup complete" }).size(19.0).strong().color(TEXT));
                    ui.add_space(4.0);
                    let verb = match report.mode {
                        DeleteMode::RecycleBin => "moved to the Recycle Bin",
                        DeleteMode::Permanent => "freed",
                    };
                    ui.label(RichText::new(format_bytes(report.bytes)).size(30.0).strong().color(ACCENT));
                    ui.label(RichText::new(verb).color(TEXT_DIM));
                });
                ui.add_space(12.0);
                egui::Grid::new("report_grid").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                    let mut line = |k: &str, v: String, color: Color32| {
                        ui.label(RichText::new(k).color(TEXT_DIM));
                        ui.label(RichText::new(v).color(color).strong());
                        ui.end_row();
                    };
                    line("Files removed", format_count(report.removed_files() as u64), TEXT);
                    line("Skipped (changed since scan)", report.skipped_changed.to_string(), if report.skipped_changed > 0 { WARN } else { TEXT });
                    line("Blocked by safety checks", report.skipped_safety.to_string(), if report.skipped_safety > 0 { WARN } else { TEXT });
                    line("Failed (in use / access denied)", report.failed.to_string(), if report.failed > 0 { DANGER } else { TEXT });
                    line("Empty folders removed", report.dirs_removed.to_string(), TEXT);
                    line("Time", format!("{:.1}s", report.elapsed.as_secs_f32()), TEXT);
                });
                ui.add_space(16.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::primary_button(ui, "Done", true).clicked() {
                        close = true;
                    }
                    if (report.failed > 0 || report.skipped_safety > 0) && widgets::secondary_button(ui, "View details", true).clicked() {
                        show_console = true;
                        close = true;
                    }
                });
            });
        if modal.should_close() || close {
            self.report_popup = None;
        }
        if show_console {
            self.console_open = true;
        }
    }
}

/// "24 hours", "3 days", "1 week" …
fn age_label(hours: u32) -> String {
    match hours {
        0 => "Don't skip".into(),
        1 => "1 hour".into(),
        168 => "1 week".into(),
        h if h >= 48 && h % 24 == 0 => format!("{} days", h / 24),
        h => format!("{h} hours"),
    }
}

fn age_combo(ui: &mut egui::Ui, hours: &mut u32) {
    const OPTIONS: [u32; 7] = [0, 6, 12, 24, 48, 72, 168];
    egui::ComboBox::from_id_salt("min_age_hours")
        .selected_text(age_label(*hours))
        .width(130.0)
        .show_ui(ui, |ui| {
            for h in OPTIONS {
                ui.selectable_value(hours, h, age_label(h));
            }
            if !OPTIONS.contains(hours) {
                let h = *hours;
                ui.selectable_value(hours, h, age_label(h));
            }
        });
}

/// "[logo] Sweepline 0.1.8 · by Abiraj Vijayanathan · GitHub · Source code", centred.
fn settings_footer(ui: &mut egui::Ui, version: &str, repo: &str) {
    let font = egui::FontId::proportional(12.0);
    let text = format!("Sweepline {version} · by {DEVELOPER} ·");
    let measure = |s: &str| ui.fonts(|f| f.layout_no_wrap(s.to_string(), font.clone(), TEXT).size().x);
    let (w_text, w_github, w_dot, w_source) = (measure(&text), measure("GitHub"), measure("·"), measure("Source code"));
    let gap = 6.0;
    let total = 16.0 + gap + w_text + gap + w_github + gap + w_dot + gap + w_source;
    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), Sense::hover());
    let mut x = row.center().x - total / 2.0;
    let y = row.center().y;
    logo::paint(ui.painter(), egui::Rect::from_center_size(egui::pos2(x + 8.0, y), egui::vec2(16.0, 16.0)));
    x += 16.0 + gap;
    ui.painter().text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, &text, font.clone(), TEXT_FAINT);
    x += w_text + gap;
    let link = |ui: &mut egui::Ui, x: f32, w: f32, label: &str, url: String| {
        let rect = egui::Rect::from_min_size(egui::pos2(x, y - 9.0), egui::vec2(w + 2.0, 18.0));
        ui.put(rect, egui::Hyperlink::from_label_and_url(RichText::new(label).size(12.0).color(ACCENT), url));
    };
    link(ui, x, w_github, "GitHub", format!("https://github.com/{GITHUB_USER}"));
    x += w_github + gap;
    ui.painter().text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, "·", font.clone(), TEXT_FAINT);
    x += w_dot + gap;
    link(ui, x, w_source, "Source code", repo.to_string());
}

fn open_in_explorer(path: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{path}\""))
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}

impl eframe::App for CleanerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.autoscan {
            // `sweepline.exe --scan` starts a (read-only) scan on launch.
            self.autoscan = false;
            self.start_scan(ctx);
            if std::env::args().any(|a| a == "--results") {
                self.view = View::Results;
            }
        }
        self.poll_jobs();
        self.poll_update(ctx);
        self.persist_settings();
        if self.rows_dirty && self.view == View::Results {
            self.rebuild_rows();
        }

        self.header(ctx);
        self.status_bar(ctx);
        if self.console_open {
            self.console(ctx);
        }
        if matches!(self.view, View::Overview | View::Results) {
            self.sidebar(ctx);
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG))
            .show(ctx, |ui| self.central(ui));

        self.window_outline(ctx);
        self.resize_edges(ctx);
        self.confirm_modal(ctx);
        self.report_modal(ctx);

        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}
