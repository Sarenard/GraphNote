use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

const REPORT_INTERVAL: Duration = Duration::from_secs(3);
const MAX_REPORTED_SCOPES: usize = 32;

static PROFILER: OnceLock<Profiler> = OnceLock::new();

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct ScopeKey {
    crate_name: &'static str,
    module: &'static str,
    file: &'static str,
    label: &'static str,
}

#[derive(Default)]
struct Totals {
    calls: u64,
    inclusive: Duration,
    exclusive: Duration,
    max: Duration,
}

struct Snapshot {
    last_report: Instant,
    scopes: HashMap<ScopeKey, Totals>,
}

struct Profiler {
    filter: Option<String>,
    started: Instant,
    snapshot: Mutex<Snapshot>,
}

#[derive(Clone, Copy)]
struct StackFrame {
    key: ScopeKey,
    child_time: Duration,
}

thread_local! {
    static SCOPE_STACK: RefCell<Vec<StackFrame>> = const { RefCell::new(Vec::new()) };
}

/// Enables profiling. `filter` is matched case-insensitively against crate, module,
/// source path, and scope label.
pub fn initialize(filter: Option<&str>) {
    let profiler = Profiler {
        filter: filter.map(normalize_filter),
        started: Instant::now(),
        snapshot: Mutex::new(Snapshot {
            last_report: Instant::now(),
            scopes: HashMap::new(),
        }),
    };
    if PROFILER.set(profiler).is_ok() {
        let target = PROFILER
            .get()
            .and_then(|profiler| profiler.filter.as_deref());
        eprintln!(
            "[notesgraph timing] enabled{}",
            target.map_or_else(String::new, |target| format!("; filter={target}"))
        );
    }
}

/// Starts a named measurement when profiling is enabled.
pub fn scope(
    crate_name: &'static str,
    module: &'static str,
    file: &'static str,
    label: &'static str,
) -> Option<ScopeGuard> {
    let profiler = PROFILER.get()?;
    let key = ScopeKey {
        crate_name,
        module,
        file,
        label,
    };
    let record = profiler.matches(key);
    SCOPE_STACK.with(|stack| {
        stack.borrow_mut().push(StackFrame {
            key,
            child_time: Duration::ZERO,
        });
    });
    Some(ScopeGuard {
        key,
        started: Instant::now(),
        record,
        _not_send: std::marker::PhantomData,
    })
}

/// Prints a snapshot at most once every three seconds. Call this from the frame loop.
pub fn report_if_due() {
    let Some(profiler) = PROFILER.get() else {
        return;
    };
    let mut snapshot = profiler
        .snapshot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = Instant::now();
    if now.duration_since(snapshot.last_report) < REPORT_INTERVAL {
        return;
    }
    let elapsed = now.duration_since(snapshot.last_report);
    snapshot.last_report = now;
    let scopes = std::mem::take(&mut snapshot.scopes);
    drop(snapshot);
    print_report(profiler, elapsed, scopes);
}

/// Prints and clears the last snapshot, including when the app exits before the interval.
pub fn flush() {
    let Some(profiler) = PROFILER.get() else {
        return;
    };
    let mut snapshot = profiler
        .snapshot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = Instant::now();
    let elapsed = now.duration_since(snapshot.last_report);
    snapshot.last_report = now;
    let scopes = std::mem::take(&mut snapshot.scopes);
    drop(snapshot);
    print_report(profiler, elapsed, scopes);
}

pub struct ScopeGuard {
    key: ScopeKey,
    started: Instant,
    record: bool,
    _not_send: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        let elapsed = self.started.elapsed();
        let child_time = SCOPE_STACK.with(|stack| {
            let mut stack = stack.borrow_mut();
            let frame = stack.pop();
            if let Some(parent) = stack.last_mut() {
                parent.child_time += elapsed;
            }
            frame
                .filter(|frame| frame.key == self.key)
                .map_or(Duration::ZERO, |frame| frame.child_time)
        });
        if !self.record {
            return;
        }
        let Some(profiler) = PROFILER.get() else {
            return;
        };
        let mut snapshot = profiler
            .snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let total = snapshot.scopes.entry(self.key).or_default();
        total.calls += 1;
        total.inclusive += elapsed;
        total.exclusive += elapsed.saturating_sub(child_time);
        total.max = total.max.max(elapsed);
    }
}

impl Profiler {
    fn matches(&self, key: ScopeKey) -> bool {
        let Some(filter) = &self.filter else {
            return true;
        };
        [key.crate_name, key.module, key.file, key.label]
            .iter()
            .any(|candidate| normalize_filter(candidate).contains(filter))
    }
}

fn normalize_filter(value: &str) -> String {
    value.replace('\\', "/").to_ascii_lowercase()
}

fn print_report(profiler: &Profiler, elapsed: Duration, scopes: HashMap<ScopeKey, Totals>) {
    let filter = profiler.filter.as_deref().map_or_else(
        || "all scopes".to_owned(),
        |filter| format!("filter: {filter}"),
    );
    eprintln!(
        "[notesgraph timing] {:.1}s; {filter}; {} scopes; session {:.1}s",
        elapsed.as_secs_f64(),
        scopes.len(),
        profiler.started.elapsed().as_secs_f64(),
    );
    let mut rows: Vec<_> = scopes.into_iter().collect();
    if rows.is_empty() {
        eprintln!("  no instrumented scopes matched during this interval");
        return;
    }
    rows.sort_unstable_by(|(_, first), (_, second)| second.exclusive.cmp(&first.exclusive));
    let measured_exclusive: Duration = rows.iter().map(|(_, totals)| totals.exclusive).sum();
    for (key, totals) in rows.into_iter().take(MAX_REPORTED_SCOPES) {
        let share = if measured_exclusive.is_zero() {
            0.0
        } else {
            totals.exclusive.as_secs_f64() / measured_exclusive.as_secs_f64() * 100.0
        };
        eprintln!(
            "  {:>7} calls  self {:>5.1}% {:>9}  total {:>9}  avg {:>8}  max {:>8}  {} [{}] — {}",
            totals.calls,
            share,
            format_duration(totals.exclusive),
            format_duration(totals.inclusive),
            format_duration(totals.inclusive / totals.calls as u32),
            format_duration(totals.max),
            key.crate_name,
            key.file,
            key.label,
        );
    }
}

fn format_duration(duration: Duration) -> String {
    if duration.as_secs() > 0 {
        format!("{:.2}s", duration.as_secs_f64())
    } else {
        format!("{:.2}ms", duration.as_secs_f64() * 1_000.0)
    }
}

#[macro_export]
macro_rules! time_scope {
    ($label:expr) => {
        $crate::scope(env!("CARGO_PKG_NAME"), module_path!(), file!(), $label)
    };
}
