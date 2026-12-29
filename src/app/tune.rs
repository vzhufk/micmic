//! Guided tuning (F6): the doctor's session as a state machine without keys.
//! Recording and measuring run on their own threads; `tune_state` tells how far
//! they are, and reports a failure of theirs once.

use super::*;
use crate::analyze;
use crate::doctor::{self, LineSpec, LineStop, Plan, Render, Take, Takes};
use crate::dsp::{Settings, rms_db};
use crate::engine::MIX;
use crate::store::Ranking;
use crate::take::Clip;
use std::collections::HashMap;

const LEVEL_HOLD: Duration = Duration::from_secs(3);
const STRENGTHS: [(&str, f32, &str, &str); 3] = [
    ("gentle", 0.5, "Proposed, gentle", "About half of the changes"),
    (
        "normal",
        1.0,
        "Proposed, normal",
        "Recommended: all the changes below",
    ),
    (
        "strong",
        1.5,
        "Proposed, strong",
        "The same changes, pushed further",
    ),
];

pub(super) struct Job {
    pub view: Tune,
    lines: Vec<(LineSpec, Option<Clip>)>,
    room: Option<Clip>,
    floor_db: f32,
    pub take: Option<Arc<Take>>,
    pub plan: Option<Arc<Plan>>,
    pub renders: HashMap<String, Render>,
    error: Option<AppError>,
    /// Ends the recording going on.
    stop: Arc<AtomicBool>,
    play_stop: Arc<AtomicBool>,
    accepted: bool,
    /// Something of this session was applied, so undo has something to put back.
    wrote: bool,
    asked: bool,
    busy: bool,
    /// What the level check heard lately: when, level and peak.
    heard: Vec<(Instant, f32, f32)>,
}

pub(super) struct Tuning {
    /// The setup tuned against (the draft, never bypassed).
    pub c: Control,
    mics: Vec<(usize, String)>,
    pub job: Arc<Mutex<Job>>,
}

pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Drop for Tuning {
    fn drop(&mut self) {
        let j = lock(&self.job);
        j.stop.store(true, Ordering::Relaxed);
        j.play_stop.store(true, Ordering::Relaxed);
    }
}

impl Job {
    fn new() -> Self {
        let lines: Vec<(LineSpec, Option<Clip>)> =
            doctor::base_lines().into_iter().map(|l| (l, None)).collect();
        let mut job = Self {
            view: Tune {
                phase: "level".into(),
                level: TuneLevel {
                    db: SILENT_DB,
                    peak: SILENT_DB,
                    verdict: "low".into(),
                },
                ..Default::default()
            },
            lines,
            room: None,
            floor_db: -80.0,
            take: None,
            plan: None,
            renders: HashMap::new(),
            error: None,
            stop: Arc::default(),
            play_stop: Arc::default(),
            accepted: false,
            wrote: false,
            asked: false,
            busy: false,
            heard: Vec::new(),
        };
        job.view.lines = job.lines.iter().map(|(l, _)| line_view(l)).collect();
        job.view.extra = extras(&[]);
        job
    }

    /// Forget what was recorded and measured.
    fn restart(&mut self) {
        let level = self.view.level.clone();
        *self = Job::new();
        self.view.level = level;
    }

    fn next_line(&mut self) {
        self.view.current = self
            .view
            .lines
            .iter()
            .position(|l| l.status != "done")
            .unwrap_or_else(|| self.view.lines.len().saturating_sub(1));
    }
}

fn line_view(l: &LineSpec) -> TuneLine {
    TuneLine {
        text: l.1.into(),
        hint: l.2.into(),
        status: "todo".into(),
        ..Default::default()
    }
}

fn extras(on: &[usize]) -> Vec<TuneExtra> {
    doctor::DRILLS
        .iter()
        .enumerate()
        .map(|(i, d)| TuneExtra {
            title: d.1.into(),
            why: if on.contains(&i) {
                "Too close to call from this take".into()
            } else {
                "Optional".into()
            },
            on: on.contains(&i),
        })
        .collect()
}

fn verdict(db: f32, peak: f32) -> &'static str {
    if peak >= -1.0 {
        "loud"
    } else if db < -42.0 {
        "low"
    } else {
        "good"
    }
}

fn step(title: &str, status: &str, note: String) -> TuneProgress {
    TuneProgress {
        title: title.into(),
        status: status.into(),
        note,
    }
}

fn option(id: &str, title: &str, note: &str) -> TuneOption {
    TuneOption {
        id: id.into(),
        title: title.into(),
        note: note.into(),
    }
}

/// Fill the findings, options, fixes and curves from a finished plan.
fn show(v: &mut Tune, take: &Take, plan: &Plan) {
    v.stats = TuneStats {
        pitch_hz: take.m.pitch.as_ref().map_or(0.0, |p| p.median_hz),
        snr_db: take.m.snr_db,
        level_db: take.m.speech_db,
        peak_db: take.m.peak_db,
    };
    v.findings = analyze::findings(&take.m, &plan.now.m)
        .into_iter()
        .map(|f| TuneFinding {
            tag: f.level.to_uppercase(),
            text: f.text,
        })
        .collect();
    v.options = vec![option(
        "keep",
        "Keep what I have now",
        "Your current settings, nothing changes",
    )];
    if !plan.is_empty() {
        v.options.extend(STRENGTHS.iter().map(|s| option(s.0, s.2, s.3)));
    }
    v.picked = if plan.is_empty() { "keep" } else { "normal" }.into();
    v.fixes = plan
        .steps
        .iter()
        .map(|s| TuneFix {
            text: s.fix.title.clone(),
            effect: doctor::effect(s.fix.aim, &s.before, &s.after).unwrap_or_default(),
        })
        .collect();
    v.score_before = plan.now.score;
    v.score_after = plan.full.score;
    v.start_from = plan
        .base
        .as_ref()
        .map_or_else(|| "your settings".into(), |b| b.1.clone());
    let sr = take.clip.sr;
    v.curve_now = super::sound::bands(&doctor::excerpt(take, &plan.now), sr);
    v.curve_proposed = super::sound::bands(&doctor::excerpt(take, &plan.full), sr);
}

/// Join the take, check it, try the profiles and fixes.
fn analyse(job: &Mutex<Job>, c: &Control, store: &Store) {
    let (clip, takes) = {
        let j = lock(job);
        let mut takes = Takes::default();
        if let Some(room) = &j.room {
            takes.push("room", room.clone());
        }
        for (l, clip) in &j.lines {
            if let Some(clip) = clip {
                takes.push(l.0, clip.clone());
            }
        }
        takes.floor_db = j.floor_db;
        (takes.clip(), takes)
    };
    let take = doctor::examine_take(c, MIX, clip);
    {
        let mut j = lock(job);
        if take.m.speech_seconds < 1.0 {
            j.error = Some(AppError::new("T4", "too little talking to measure"));
            j.view.phase = "lines".into();
            j.busy = false;
            return;
        }
        if !j.accepted && take.problems.iter().any(|p| p.redo) {
            j.view.issues = take
                .problems
                .iter()
                .map(|p| TuneIssue {
                    mark: if p.redo { "todo" } else { "info" }.into(),
                    title: p.text.clone(),
                    ..Default::default()
                })
                .collect();
            j.view.phase = "takecheck".into();
            j.busy = false;
            return;
        }
        j.view.progress[0] = step("Finding speech and room tone", "ok", "done".into());
        j.view.progress[1].status = "wait".into();
    }
    let profiles = doctor::choices(store);
    let plan = doctor::plan(c, MIX, &take, &profiles);
    store.save_ranking(&Ranking {
        layer: String::new(),
        ranked: plan.ranked.iter().map(|r| (r.0.clone(), r.2)).collect(),
    });
    let mut j = lock(job);
    let n = plan.ranked.len();
    j.view.progress = vec![
        step("Finding speech and room tone", "ok", "done".into()),
        step("Trying every profile, yours too", "ok", format!("{n} of {n}")),
        step(
            "Trying small fixes, one at a time",
            "ok",
            format!("{} kept", plan.steps.len()),
        ),
        step("Keeping only what really helps", "ok", "done".into()),
    ];
    let unsure = if j.asked {
        Vec::new()
    } else {
        doctor::unsure(&take, &plan, &takes)
    };
    j.asked = true;
    show(&mut j.view, &take, &plan);
    j.view.extra = extras(&unsure);
    j.view.phase = if unsure.is_empty() { "findings" } else { "extra" }.into();
    j.take = Some(Arc::new(take));
    j.plan = Some(Arc::new(plan));
    j.renders.clear();
    j.busy = false;
}

fn not_tuning() -> AppError {
    AppError::other("tuning has not started")
}

impl App {
    fn tuning<R>(&self, f: impl FnOnce(&Tuning, &mut Job) -> Result<R>) -> Result<R> {
        let i = self.lock();
        let t = i.tune.as_ref().ok_or_else(not_tuning)?;
        let mut j = lock(&t.job);
        f(t, &mut j)
    }

    pub fn tune_start(&self) -> Result<Tune> {
        {
            let mut i = self.lock();
            let present = self.devices(&mut i).inputs;
            let mut c = i.draft.clone();
            c.bypass = false;
            let fixed = (!c.auto && !c.blend).then_some(c.fixed);
            let mics: Vec<(usize, String)> = c
                .mics
                .iter()
                .enumerate()
                .filter(|(k, m)| present.contains(&m.name) && fixed.map_or(m.on, |f| f == *k))
                .map(|(k, m)| (k, m.name.clone()))
                .collect();
            if mics.is_empty() {
                return Err(AppError::new("E1", "no chosen mic is connected"));
            }
            i.monitor = None;
            i.tune = Some(Tuning {
                c,
                mics,
                job: Arc::new(Mutex::new(Job::new())),
            });
        }
        self.tune_state()
    }

    pub fn tune_state(&self) -> Result<Tune> {
        let mut i = self.lock();
        let present = self.devices(&mut i).inputs;
        let levels = self.levels(&mut i, &present);
        let t = i.tune.as_ref().ok_or_else(not_tuning)?;
        let mut j = lock(&t.job);
        if let Some(e) = j.error.take() {
            return Err(e);
        }
        // While a take is recorded the meter shows the recording itself.
        let recording = j.view.room.recording || j.view.lines.iter().any(|l| l.status == "recording");
        if !recording {
            let heard = levels.iter().filter(|l| t.mics.iter().any(|m| m.1 == l.name));
            let (db, peak) = heard.fold((SILENT_DB, SILENT_DB), |a, l| {
                (a.0.max(l.rms_db), a.1.max(l.peak_db))
            });
            // Judged over the last seconds: a breath between words is not "too quiet".
            let now = Instant::now();
            j.heard.retain(|h| now - h.0 < LEVEL_HOLD);
            j.heard.push((now, db, peak));
            let (top_db, top_peak) = j
                .heard
                .iter()
                .fold((SILENT_DB, SILENT_DB), |a, h| (a.0.max(h.1), a.1.max(h.2)));
            j.view.level = TuneLevel {
                db,
                peak,
                verdict: if j.view.phase == "level" {
                    verdict(top_db, top_peak).into()
                } else {
                    j.view.level.verdict.clone()
                },
            };
        }
        Ok(j.view.clone())
    }

    /// Record the silent room; a second call starts the take over.
    pub fn tune_room(&self) -> Result<Tune> {
        let audio = self.audio.clone();
        self.tuning(|t, j| {
            if j.busy {
                return Err(AppError::other("still busy"));
            }
            j.restart();
            j.busy = true;
            j.view.phase = "room".into();
            j.view.room = TuneRoom {
                recording: true,
                seconds_left: doctor::QUIET_SECS,
            };
            let (job, mics, stop) = (t.job.clone(), t.mics.clone(), j.stop.clone());
            std::thread::spawn(move || {
                let got = audio.record(&mics, doctor::QUIET_SECS, &mut |at, rms, peak| {
                    let mut j = lock(&job);
                    j.view.room.seconds_left = (doctor::QUIET_SECS - at).max(0.0);
                    (j.view.level.db, j.view.level.peak) = (rms, peak);
                    drop(j);
                    !stop.load(Ordering::Relaxed)
                });
                let mut j = lock(&job);
                j.busy = false;
                j.view.room = TuneRoom::default();
                match got {
                    Ok(clip) => {
                        j.floor_db = clip
                            .mics
                            .iter()
                            .map(|m| rms_db(&m[m.len() / 6..]))
                            .fold(-120.0, f32::max);
                        j.room = Some(clip);
                        j.view.phase = "lines".into();
                    }
                    Err(e) => {
                        j.error = Some(AppError::new("T3", e));
                        j.view.phase = "level".into();
                    }
                }
            });
            Ok(j.view.clone())
        })
    }

    /// Start recording line `index`, or stop it when it is being recorded. It also
    /// stops by itself at a long pause.
    pub fn tune_line(&self, index: usize) -> Result<Tune> {
        let audio = self.audio.clone();
        self.tuning(|t, j| {
            if j.view.lines.get(index).is_some_and(|l| l.status == "recording") {
                j.stop.store(true, Ordering::Relaxed);
                return Ok(j.view.clone());
            }
            if j.busy || j.room.is_none() {
                return Err(AppError::other("record the room first, one line at a time"));
            }
            let spec = j
                .lines
                .get(index)
                .ok_or_else(|| AppError::other("no such line"))?
                .0;
            j.busy = true;
            j.stop = Arc::default();
            j.view.phase = "lines".into();
            j.view.current = index;
            j.view.lines[index] = TuneLine {
                status: "recording".into(),
                ..line_view(&spec)
            };
            let (job, mics, stop, floor) = (t.job.clone(), t.mics.clone(), j.stop.clone(), j.floor_db);
            std::thread::spawn(move || {
                let (mut pause, mut last) = (LineStop::default(), 0.0);
                let got = audio.record(&mics, doctor::MAX_LINE_SECS, &mut |at, rms, peak| {
                    let done = pause.tick(rms, floor, at - last);
                    last = at;
                    let mut j = lock(&job);
                    (j.view.lines[index].seconds, j.view.lines[index].db) = (at, rms);
                    (j.view.level.db, j.view.level.peak) = (rms, peak);
                    !(done || stop.load(Ordering::Relaxed))
                });
                let mut j = lock(&job);
                j.busy = false;
                match got {
                    Ok(clip) => {
                        let problem = doctor::judge(&clip, floor, spec.2 == doctor::SOFT).err();
                        let db = clip.mics.iter().map(|m| rms_db(m)).fold(-120.0, f32::max);
                        j.view.lines[index] = TuneLine {
                            status: "done".into(),
                            seconds: clip.len() as f32 / clip.sr,
                            db,
                            problem: problem.clone(),
                            ..line_view(&spec)
                        };
                        j.lines[index].1 = Some(clip);
                        // A bad line stays up, to record again or go past.
                        if problem.is_none() {
                            j.next_line();
                        }
                    }
                    Err(e) => {
                        j.view.lines[index] = line_view(&spec);
                        j.lines[index].1 = None;
                        j.error = Some(AppError::new("T3", e));
                    }
                }
            });
            Ok(j.view.clone())
        })
    }

    fn measure(&self, accept: bool) -> Result<Tune> {
        let store = self.store.clone();
        self.tuning(|t, j| {
            if j.busy {
                return Err(AppError::other("still busy"));
            }
            if j.room.is_none() || j.lines.iter().all(|l| l.1.is_none()) {
                return Err(AppError::new("T4", "nothing recorded yet"));
            }
            j.accepted |= accept;
            j.busy = true;
            j.view.phase = "measuring".into();
            j.view.issues.clear();
            j.view.progress = vec![
                step("Finding speech and room tone", "wait", String::new()),
                step("Trying every profile, yours too", "todo", String::new()),
                step("Trying small fixes, one at a time", "todo", String::new()),
                step("Keeping only what really helps", "todo", String::new()),
            ];
            let (job, c) = (t.job.clone(), t.c.clone());
            std::thread::spawn(move || analyse(&job, &c, &store));
            Ok(j.view.clone())
        })
    }

    pub fn tune_analyse(&self) -> Result<Tune> {
        self.measure(false)
    }

    /// Takecheck: accept the take despite its issues. Findings: on to the proposal.
    pub fn tune_continue(&self) -> Result<Tune> {
        let phase = self.tuning(|_, j| Ok(j.view.phase.clone()))?;
        match phase.as_str() {
            "takecheck" => self.measure(true),
            "findings" => self.tuning(|_, j| {
                j.view.phase = "proposal".into();
                Ok(j.view.clone())
            }),
            _ => self.tune_state(),
        }
    }

    /// Add the lines of the picked extra sets (indices into `extra`); none picked
    /// goes on without them.
    pub fn tune_extra(&self, picked: &[usize]) -> Result<Tune> {
        self.tuning(|_, j| {
            if j.busy || j.plan.is_none() {
                return Err(AppError::other("measure a take first"));
            }
            if picked.is_empty() {
                j.view.phase = "findings".into();
                return Ok(j.view.clone());
            }
            for &i in picked.iter().filter(|i| **i < doctor::DRILLS.len()) {
                for spec in doctor::drill_lines(i) {
                    if !j.lines.iter().any(|l| l.0.1 == spec.1) {
                        j.lines.push((spec, None));
                        j.view.lines.push(line_view(&spec));
                    }
                }
            }
            j.view.phase = "lines".into();
            j.next_line();
            Ok(j.view.clone())
        })
    }

    /// The take rendered as option `which` would sound.
    pub(super) fn rendered(t: &Tuning, j: &mut Job, which: &str) -> Result<Render> {
        let (Some(take), Some(plan)) = (j.take.clone(), j.plan.clone()) else {
            return Err(AppError::other("no proposal yet"));
        };
        if let Some(r) = j.renders.get(which) {
            return Ok(r.clone());
        }
        let r = match which {
            "keep" => plan.now.clone(),
            "normal" => plan.full.clone(),
            "gentle" | "strong" => {
                let k = STRENGTHS.iter().find(|s| s.0 == which).map_or(1.0, |s| s.1);
                let s: Settings = analyze::blend(&plan.from, &plan.full.settings, k);
                doctor::render(&t.c, MIX, &take, Some(s))
            }
            _ => return Err(AppError::other(format!("no option {which}"))),
        };
        j.renders.insert(which.into(), r.clone());
        Ok(r)
    }

    /// Play a few seconds of option `which` to headphones.
    pub fn tune_play(&self, which: &str) -> Result<()> {
        let phones = {
            let mut i = self.lock();
            self.phones(&mut i)
                .ok_or_else(|| AppError::new("T5", "no headphones found"))?
        };
        let audio = self.audio.clone();
        self.tuning(|t, j| {
            let r = App::rendered(t, j, which)?;
            let take = j.take.clone().ok_or_else(not_tuning)?;
            let x = doctor::excerpt(&take, &r);
            j.play_stop.store(true, Ordering::Relaxed);
            j.play_stop = Arc::default();
            let (job, stop) = (t.job.clone(), j.play_stop.clone());
            std::thread::spawn(move || {
                if let Err(e) = audio.play(&phones, &x, take.clip.sr, &stop) {
                    lock(&job).error = Some(AppError::new("T5", e));
                }
            });
            Ok(())
        })
    }

    /// The draft follows what tuning wrote to config.json.
    fn take_up(&self, i: &mut Inner) {
        self.refresh(i);
        i.draft.settings = i.base.settings;
        i.draft.profile = i.base.profile.clone();
        i.draft.voice = i.base.voice;
        i.draft.bypass = i.base.bypass;
    }

    /// Apply option `which` to what callers hear (at once). `keep` changes nothing.
    pub fn tune_apply(&self, which: &str) -> Result<Tune> {
        let mut i = self.lock();
        let t = i.tune.as_ref().ok_or_else(not_tuning)?;
        let view = {
            let mut j = lock(&t.job);
            let r = App::rendered(t, &mut j, which)?;
            if which != "keep" {
                // A first setup has no config.json yet.
                if !self.store.config_path().exists() {
                    self.store
                        .save_control(&i.base)
                        .map_err(|e| AppError::new("F1", e))?;
                }
                let plan = j.plan.clone().ok_or_else(not_tuning)?;
                let id = match &plan.base {
                    Some((id, _)) if plan.steps.is_empty() && which == "normal" => id.clone(),
                    _ => String::new(),
                };
                doctor::save(&self.store, "", r.settings, id)
                    .map_err(|e| AppError::new("F1", e.to_string()))?;
                j.wrote = true;
            }
            j.view.picked = which.into();
            j.view.phase = "applied".into();
            j.view.clone()
        };
        if which != "keep" {
            self.take_up(&mut i);
        }
        Ok(view)
    }

    /// Save what was applied as a profile.
    pub fn tune_name(&self, name: &str) -> Result<State> {
        self.edit(|app, i| {
            let mut c = app.store.read_control().map_err(|e| AppError::new("E2", e))?;
            let p = crate::profile::Profile::from_control(name, "", &c, false);
            if p.name.is_empty() {
                return Err(AppError::other("the name is empty"));
            }
            let (id, _) = app.store.save_unique(&p)?;
            c.profile = id;
            app.store.save_control(&c).map_err(|e| AppError::new("F1", e))?;
            app.take_up(i);
            Ok(())
        })
    }

    /// Put back what the last applied tuning replaced.
    pub fn tune_undo(&self) -> Result<Tune> {
        let mut i = self.lock();
        // "Keep what I have now" wrote nothing: the last undo is an older tuning's.
        let kept = i.tune.as_ref().is_some_and(|t| {
            let j = lock(&t.job);
            j.view.phase == "applied" && !j.wrote
        });
        if !kept {
            doctor::undo(&self.store).map_err(|e| AppError::other(e.to_string()))?;
            self.take_up(&mut i);
        }
        Ok(match &i.tune {
            Some(t) => {
                let mut j = lock(&t.job);
                j.wrote = false;
                if j.plan.is_some() {
                    j.view.phase = "proposal".into();
                }
                j.view.clone()
            }
            None => Job::new().view,
        })
    }

    pub fn tune_cancel(&self) -> Result<State> {
        self.edit(|_, i| {
            i.tune = None;
            Ok(())
        })
    }
}
