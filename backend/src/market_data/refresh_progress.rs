use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex, PoisonError,
    },
    time::Instant,
};

use serde::Serialize;

use super::RefreshMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RefreshStep {
    SymbolMatching,
    Prices,
    ExchangeRates,
    CompanyFigures,
    PriceHistory,
    MarketIndexes,
}

impl RefreshStep {
    fn view(self) -> StepView {
        let (id, label) = match self {
            Self::SymbolMatching => ("symbol_matching", "Matching price sources"),
            Self::Prices => ("prices", "Prices"),
            Self::ExchangeRates => ("exchange_rates", "Exchange rates"),
            Self::CompanyFigures => ("company_figures", "Company figures"),
            Self::PriceHistory => ("price_history", "Price history"),
            Self::MarketIndexes => ("market_indexes", "Market indexes"),
        };
        StepView { id, label }
    }
}

// Parts are available when passes report their per-list counts.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepPart {
    ReportCurrencyRates,
    ReportDates,
    Figures,
    ReportDayChecks,
}

impl StepPart {
    fn view(self) -> StepView {
        let (id, label) = match self {
            Self::ReportCurrencyRates => ("report_currency_rates", "Report-currency rates"),
            Self::ReportDates => ("report_dates", "Report dates"),
            Self::Figures => ("figures", "Company figures"),
            Self::ReportDayChecks => ("report_day_checks", "Report-day checks"),
        };
        StepView { id, label }
    }
}

pub(super) fn planned_steps(mode: RefreshMode) -> Vec<RefreshStep> {
    use RefreshStep::*;
    let mut steps = vec![SymbolMatching, Prices, ExchangeRates];
    if mode == RefreshMode::Latest {
        steps.extend([CompanyFigures, PriceHistory, MarketIndexes]);
    }
    steps
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Starting,
    Step,
    Finishing,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct StepView {
    id: &'static str,
    label: &'static str,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct RefreshProgressView {
    stage: Stage,
    steps: Vec<StepView>,
    step_index: Option<usize>,
    part: Option<StepView>,
    done: usize,
    total: Option<usize>,
    prices_published: bool,
}

#[derive(Default)]
pub(crate) struct RefreshState {
    pub(crate) refreshing: bool,
    pub(crate) progress: Option<RefreshProgressView>,
}

#[derive(Default)]
pub(super) struct RefreshProgressStore {
    run: Mutex<Option<RunProgress>>,
    #[cfg(test)]
    events: Mutex<Vec<ProgressEvent>>,
}

pub(super) struct RunProgress {
    run_id: i64,
    owner: String,
    steps: Vec<RefreshStep>,
    stage: Stage,
    step_index: Option<usize>,
    step_active: bool,
    step: Option<Arc<PassProgress>>,
    part: Option<(StepPart, Arc<PassProgress>)>,
    prices_published: bool,
}

// The guard keeps its counts and start time for logging even if the heartbeat
// clears the run while a provider call is still in flight.
struct PassProgress {
    started: Instant,
    done: AtomicUsize,
    total: Option<usize>,
}

impl PassProgress {
    fn new(total: Option<usize>) -> Self {
        Self {
            started: Instant::now(),
            done: AtomicUsize::new(0),
            total,
        }
    }

    fn done(&self) -> usize {
        self.done.load(Ordering::Relaxed)
    }
}

fn log_total(total: Option<usize>) -> String {
    total.map_or_else(|| "none".to_owned(), |total| total.to_string())
}

impl RunProgress {
    fn matches(&self, run_id: i64, owner: &str) -> bool {
        self.run_id == run_id && self.owner == owner
    }

    fn visible_pass(&self) -> Option<&PassProgress> {
        self.part
            .as_ref()
            .map(|(_, progress)| progress.as_ref())
            .or(self.step.as_deref())
    }
}

pub(super) fn progress_view(run: &RunProgress) -> RefreshProgressView {
    let pass = run.visible_pass().filter(|_| run.stage == Stage::Step);
    RefreshProgressView {
        stage: run.stage,
        steps: run.steps.iter().map(|step| step.view()).collect(),
        step_index: run.step_index.filter(|_| run.stage == Stage::Step),
        part: run.part.as_ref().map(|(part, _)| part.view()),
        done: pass.map_or(0, PassProgress::done),
        total: pass.and_then(|progress| progress.total),
        prices_published: run.prices_published,
    }
}

impl RefreshProgressStore {
    pub(super) fn start(
        self: &Arc<Self>,
        run_id: i64,
        owner: &str,
        mode: RefreshMode,
    ) -> ProgressReporter {
        *self.run.lock().unwrap_or_else(PoisonError::into_inner) = Some(RunProgress {
            run_id,
            owner: owner.to_owned(),
            steps: planned_steps(mode),
            stage: Stage::Starting,
            step_index: None,
            step_active: false,
            step: None,
            part: None,
            prices_published: false,
        });
        ProgressReporter {
            store: Some(Arc::clone(self)),
            run_id,
            owner: owner.into(),
        }
    }

    pub(super) fn view_for_claim(&self, run_id: i64, owner: &str) -> Option<RefreshProgressView> {
        self.run
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .filter(|run| run.matches(run_id, owner))
            .map(progress_view)
    }

    #[cfg(test)]
    pub(super) fn active_step(&self) -> Option<RefreshStep> {
        let slot = self.run.lock().unwrap_or_else(PoisonError::into_inner);
        let run = slot.as_ref().filter(|run| run.step_active)?;
        run.step_index
            .and_then(|index| run.steps.get(index))
            .copied()
    }

    #[cfg(test)]
    pub(super) fn events(&self) -> Vec<ProgressEvent> {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    #[cfg(test)]
    fn record(&self, run_id: i64, kind: ProgressEventKind) {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(ProgressEvent { run_id, kind });
    }
}

#[derive(Clone)]
pub(crate) struct ProgressReporter {
    store: Option<Arc<RefreshProgressStore>>,
    run_id: i64,
    owner: Arc<str>,
}

impl ProgressReporter {
    #[cfg(test)]
    pub(super) fn detached() -> Self {
        Self {
            store: None,
            run_id: 0,
            owner: "".into(),
        }
    }

    fn update<T>(&self, update: impl FnOnce(&mut RunProgress) -> T) -> Option<T> {
        let store = self.store.as_ref()?;
        store
            .run
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
            .filter(|run| run.matches(self.run_id, &self.owner))
            .map(update)
    }

    pub(super) fn begin_step(&self, step: RefreshStep, total: Option<usize>) -> StepGuard {
        let progress = Arc::new(PassProgress::new(total));
        self.started(step, None, &progress);
        self.update(|run| {
            if let Some(index) = run.steps.iter().position(|planned| *planned == step) {
                run.stage = Stage::Step;
                run.step_index = Some(index);
                run.step_active = true;
                run.step = Some(Arc::clone(&progress));
                run.part = None;
            }
        });
        StepGuard::new(self, step, None, progress)
    }

    pub(super) fn begin_part(&self, part: StepPart, total: Option<usize>) -> PartGuard {
        let step = RefreshStep::CompanyFigures;
        let progress = Arc::new(PassProgress::new(total));
        self.started(step, Some(part), &progress);
        self.update(|run| {
            if run.step_active
                && run.step_index.and_then(|index| run.steps.get(index)) == Some(&step)
            {
                run.part = Some((part, Arc::clone(&progress)));
            }
        });
        StepGuard::new(self, step, Some(part), progress)
    }

    pub(super) fn advance(&self) {
        self.update(|run| {
            if let Some(pass) = run.visible_pass().filter(|_| run.step_active) {
                let done = pass
                    .done()
                    .saturating_add(1)
                    .min(pass.total.unwrap_or(usize::MAX));
                pass.done.store(done, Ordering::Relaxed);
                #[cfg(test)]
                self.record(ProgressEventKind::Advance { done });
            }
        });
    }

    pub(super) fn skip_step(&self, step: RefreshStep) {
        self.update(|run| {
            if let Some(index) = run.steps.iter().position(|planned| *planned == step) {
                // A step that has begun stays listed, so `step_index` keeps naming it.
                if run.step_index == Some(index) {
                    return;
                }
                run.steps.remove(index);
                if let Some(current) = &mut run.step_index {
                    if index < *current {
                        *current -= 1;
                    }
                }
                #[cfg(test)]
                self.record(ProgressEventKind::Skip(step));
            }
        });
    }

    pub(super) fn prices_published(&self) {
        self.update(|run| run.prices_published = true);
    }

    pub(super) fn finishing(&self) {
        self.update(|run| {
            run.stage = Stage::Finishing;
            run.step_active = false;
            run.part = None;
            #[cfg(test)]
            self.record(ProgressEventKind::Finishing);
        });
    }

    pub(super) fn clear(&self) {
        if let Some(store) = &self.store {
            let mut slot = store.run.lock().unwrap_or_else(PoisonError::into_inner);
            if slot
                .as_ref()
                .is_some_and(|run| run.matches(self.run_id, &self.owner))
            {
                *slot = None;
                #[cfg(test)]
                self.record(ProgressEventKind::Clear);
            }
        }
    }

    fn started(&self, step: RefreshStep, part: Option<StepPart>, pass: &PassProgress) {
        let run_id = self.run_id;
        let step_id = step.view().id;
        let total = log_total(pass.total);
        if let Some(part) = part {
            let part_id = part.view().id;
            crate::engine_info!("market data refresh part started run_id={run_id} step={step_id} part={part_id} total={total}");
        } else {
            crate::engine_info!(
                "market data refresh step started run_id={run_id} step={step_id} total={total}"
            );
        }
        #[cfg(test)]
        self.record(ProgressEventKind::Begin { step, part });
    }

    #[cfg(test)]
    pub(super) fn claim_released(&self) {
        self.record(ProgressEventKind::ClaimReleased);
    }

    #[cfg(test)]
    fn record(&self, kind: ProgressEventKind) {
        if let Some(store) = &self.store {
            store.record(self.run_id, kind);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepOutcome {
    Completed,
    Interrupted,
    Error,
    LeaseLost,
    ProviderStopped,
}

impl StepOutcome {
    fn id(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Interrupted => "interrupted",
            Self::Error => "error",
            Self::LeaseLost => "lease_lost",
            Self::ProviderStopped => "provider_stopped",
        }
    }
}

#[must_use]
pub(super) struct StepGuard {
    reporter: ProgressReporter,
    step: RefreshStep,
    part: Option<StepPart>,
    progress: Arc<PassProgress>,
    outcome: StepOutcome,
}

type PartGuard = StepGuard;

impl StepGuard {
    fn new(
        reporter: &ProgressReporter,
        step: RefreshStep,
        part: Option<StepPart>,
        progress: Arc<PassProgress>,
    ) -> Self {
        Self {
            reporter: reporter.clone(),
            step,
            part,
            progress,
            outcome: StepOutcome::Interrupted,
        }
    }

    pub(super) fn fail(&mut self, outcome: StepOutcome) {
        self.outcome = outcome;
    }

    pub(super) fn finish_result<T>(
        mut self,
        result: &Result<T, super::refresh_contract::MarketDataError>,
    ) {
        use super::refresh_contract::MarketDataError;
        self.outcome = match result {
            Ok(_) => StepOutcome::Completed,
            Err(MarketDataError::LeaseLost) => StepOutcome::LeaseLost,
            Err(_) => StepOutcome::Error,
        };
    }

    pub(super) fn finish(mut self) {
        self.outcome = StepOutcome::Completed;
    }
}

impl Drop for StepGuard {
    fn drop(&mut self) {
        let progress = &self.progress;
        self.reporter.update(|run| {
            if self.part.is_some() {
                if run
                    .part
                    .as_ref()
                    .is_some_and(|(_, active)| Arc::ptr_eq(active, progress))
                {
                    run.part = None;
                }
            } else if run
                .step
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, progress))
            {
                run.step_active = false;
                run.part = None;
            }
        });
        let run_id = self.reporter.run_id;
        let step_id = self.step.view().id;
        let outcome = self.outcome.id();
        let duration_ms = progress.started.elapsed().as_millis();
        // Advances go through the live run slot. After a lost lease clears it,
        // the finish records the count at the time of clearing.
        let done = progress.done();
        let total = log_total(progress.total);
        if let Some(part) = self.part {
            let part_id = part.view().id;
            crate::engine_info!("market data refresh part finished run_id={run_id} step={step_id} part={part_id} outcome={outcome} duration_ms={duration_ms} done={done} total={total}");
        } else {
            crate::engine_info!("market data refresh step finished run_id={run_id} step={step_id} outcome={outcome} duration_ms={duration_ms} done={done} total={total}");
        }
        #[cfg(test)]
        self.reporter.record(ProgressEventKind::Finish {
            step: self.step,
            part: self.part,
            outcome: self.outcome,
            done,
            total: progress.total,
        });
    }
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ProgressEvent {
    pub(super) run_id: i64,
    pub(super) kind: ProgressEventKind,
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ProgressEventKind {
    Begin {
        step: RefreshStep,
        part: Option<StepPart>,
    },
    Advance {
        done: usize,
    },
    Finish {
        step: RefreshStep,
        part: Option<StepPart>,
        outcome: StepOutcome,
        done: usize,
        total: Option<usize>,
    },
    Skip(RefreshStep),
    Finishing,
    ClaimReleased,
    Clear,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn progress_view_reports_starting_and_finishing() {
        let mut run = RunProgress {
            run_id: 1,
            owner: "test-owner".into(),
            steps: planned_steps(RefreshMode::Latest),
            stage: Stage::Starting,
            step_index: None,
            step_active: false,
            step: None,
            part: None,
            prices_published: false,
        };
        let starting = serde_json::to_value(progress_view(&run)).unwrap();
        assert_eq!(starting["stage"], "starting");
        assert_eq!(starting.get("step_index"), Some(&Value::Null));

        run.stage = Stage::Finishing;
        run.step_index = Some(run.steps.len() - 1);
        let finishing = serde_json::to_value(progress_view(&run)).unwrap();
        assert_eq!(finishing["stage"], "finishing");
        assert_eq!(finishing.get("step_index"), Some(&Value::Null));
    }

    #[test]
    fn passes_begun_after_lease_loss_still_record_start_and_finish() {
        let store = Arc::new(RefreshProgressStore::default());
        let run_id = 1;
        let owner = "test-owner";
        let reporter = store.start(run_id, owner, RefreshMode::Latest);
        reporter.clear();

        let step = RefreshStep::CompanyFigures;
        let part = StepPart::Figures;
        let mut step_guard = reporter.begin_step(step, None);
        let mut part_guard = reporter.begin_part(part, Some(2));
        part_guard.fail(StepOutcome::LeaseLost);
        drop(part_guard);
        step_guard.fail(StepOutcome::LeaseLost);
        drop(step_guard);

        assert!(store.view_for_claim(run_id, owner).is_none());
        let events = store.events();
        assert!(events.iter().all(|event| event.run_id == run_id));
        let kinds: Vec<_> = events.into_iter().map(|event| event.kind).collect();
        assert_eq!(
            kinds,
            [
                ProgressEventKind::Clear,
                ProgressEventKind::Begin { step, part: None },
                ProgressEventKind::Begin {
                    step,
                    part: Some(part),
                },
                ProgressEventKind::Finish {
                    step,
                    part: Some(part),
                    outcome: StepOutcome::LeaseLost,
                    done: 0,
                    total: Some(2),
                },
                ProgressEventKind::Finish {
                    step,
                    part: None,
                    outcome: StepOutcome::LeaseLost,
                    done: 0,
                    total: None,
                },
            ]
        );
    }

    #[test]
    fn advance_never_exceeds_a_known_total() {
        let store = Arc::new(RefreshProgressStore::default());
        let reporter = store.start(1, "test-owner", RefreshMode::Latest);
        for (total, done) in [(Some(2), 2), (Some(0), 0), (None, 3)] {
            let step = reporter.begin_step(RefreshStep::Prices, total);
            for _ in 0..3 {
                reporter.advance();
            }
            assert_eq!(store.view_for_claim(1, "test-owner").unwrap().done, done);
            step.finish();
        }
    }

    #[test]
    fn planned_steps_follow_the_refresh_mode() {
        let latest = [
            ("symbol_matching", "Matching price sources"),
            ("prices", "Prices"),
            ("exchange_rates", "Exchange rates"),
            ("company_figures", "Company figures"),
            ("price_history", "Price history"),
            ("market_indexes", "Market indexes"),
        ];
        for (mode, expected) in [
            (RefreshMode::Latest, &latest[..]),
            (RefreshMode::Backfill, &latest[..3]),
        ] {
            let actual: Vec<_> = planned_steps(mode)
                .into_iter()
                .map(|step| {
                    let StepView { id, label } = step.view();
                    (id, label)
                })
                .collect();
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn skipping_a_step_removes_it_from_the_count() {
        let store = Arc::new(RefreshProgressStore::default());
        let reporter = store.start(1, "test-owner", RefreshMode::Latest);
        reporter
            .begin_step(RefreshStep::PriceHistory, None)
            .finish();
        reporter.skip_step(RefreshStep::MarketIndexes);

        let view = store.view_for_claim(1, "test-owner").unwrap();
        assert_eq!(view.steps.len(), 5);
        assert_eq!(view.steps[view.step_index.unwrap()].id, "price_history");
    }

    #[test]
    fn a_step_that_has_begun_is_not_skipped() {
        let store = Arc::new(RefreshProgressStore::default());
        let reporter = store.start(1, "test-owner", RefreshMode::Latest);
        let _indexes = reporter.begin_step(RefreshStep::MarketIndexes, None);
        reporter.skip_step(RefreshStep::MarketIndexes);

        let view = store.view_for_claim(1, "test-owner").unwrap();
        assert_eq!(view.steps.len(), 6);
        assert_eq!(view.steps[view.step_index.unwrap()].id, "market_indexes");
    }

    #[test]
    fn progress_is_shown_only_for_the_live_claims_run_and_owner() {
        let store = Arc::new(RefreshProgressStore::default());
        store.start(1, "test-owner", RefreshMode::Latest);

        assert!(store.view_for_claim(1, "test-owner").is_some());
        assert!(store.view_for_claim(2, "test-owner").is_none());
        assert!(store.view_for_claim(1, "other-owner").is_none());
    }

    #[test]
    fn a_stale_reporter_cannot_overwrite_a_newer_run() {
        let store = Arc::new(RefreshProgressStore::default());
        let stale = store.start(1, "test-owner", RefreshMode::Latest);
        let current = store.start(2, "test-owner", RefreshMode::Latest);
        let _step = current.begin_step(RefreshStep::Prices, Some(2));
        current.advance();
        let before = store.view_for_claim(2, "test-owner").unwrap();

        stale.advance();
        assert_eq!(store.view_for_claim(2, "test-owner"), Some(before));
        let before = store.view_for_claim(2, "test-owner").unwrap();
        let _stale_step = stale.begin_step(RefreshStep::ExchangeRates, Some(9));
        assert_eq!(store.view_for_claim(2, "test-owner"), Some(before));
    }
}
