//! Reads the files of one kind, five times a second (rules 1, 3, 9, 12, 13 and 14). Files are read on a thread of their own
//! without holding anything, so a PC that does not answer holds up neither the page nor the other kind of file. What
//! was read is saved in one transaction with how far the file was read; only then it counts.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use domain::ist::{ist_day, start_of_day};
use domain::master_file::{FileKind, Layout, TradedContract, file_of_day, recount};
use domain::mirroring::Segment;
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use uuid::Uuid;

use super::Shared;
use super::book::{BookTrade, FileId, plain};
use super::source::{Source, file_words};
use super::state::{Again, Compared, Parsed, State, Status, Unreachable};
use super::store::{self, NewLine, Progress};
use super::tail::{self, CannotRead, Compare, Cursor, Look, NewLines};
use crate::actions::{self, Action, ActionCode, Who};
use crate::events::EngineEvent;
use crate::mirroring;

/// Rule 1: a trade is mirrored soon only when it is read soon. Without new lines a look reads a few kilobytes.
const EVERY: Duration = Duration::from_millis(200);
/// How often every byte that was read is compared, to find a change in the middle of a file.
const COMPARE_EVERYTHING_EVERY: SignedDuration = SignedDuration::from_secs(30);
/// A file that was written again is read whole at each look, so it is looked at less often.
const READ_AGAIN_EVERY: SignedDuration = SignedDuration::from_secs(1);
/// A folder that has not answered after this long cannot be reached, although Windows is still trying.
const ANSWER_TIME: Duration = Duration::from_secs(5);
/// Rule 14: how long a file that was written again gets to be complete.
const TIME_TO_COMPLETE: SignedDuration = SignedDuration::from_secs(10);

/// One file to look at.
#[derive(Debug, Clone)]
struct Task {
    file: FileId,
    path: PathBuf,
    layouts: Vec<Layout>,
    ask: Ask,
}

#[derive(Debug, Clone, Copy)]
enum Ask {
    /// The lines after the cursor.
    ReadOn(Cursor, Compare),
    /// The whole file, to compare it with what was counted. With a cursor: only when it changed since then.
    ReadAgain(Option<Cursor>),
}

enum Answer {
    Look(Look),
    /// The whole new file.
    All(Lines, Cursor),
    Unchanged,
}

pub(super) fn spawn(shared: Arc<Shared>, kind: FileKind, mut stop: watch::Receiver<bool>) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = round(&shared, kind) => {}
                _ = stop.changed() => break,
            }
            tokio::select! {
                () = tokio::time::sleep(EVERY) => {}
                () = shared.wake(kind).notified() => {}
                _ = stop.changed() => break,
            }
        }
    })
}

/// Looks at every file of the kind once.
pub(super) async fn round(shared: &Arc<Shared>, kind: FileKind) {
    let now = shared.clock.now();
    let (source, tasks) = {
        let state = shared.state.lock().await;
        let Some(running) = state.sources.get(&kind).filter(|running| running.source.is_on) else { return };
        (running.source.clone(), plan(&state, &running.source, now))
    };
    let mut all_answered = true;
    for task in tasks {
        let mut next = Some(task);
        while let Some(task) = next.take() {
            let answer = match ask(shared, &source, &task).await {
                Ok(answer) => Ok(answer),
                Err(CannotRead::Folder(words)) => {
                    lost(shared, &source, &words).await;
                    return;
                }
                Err(CannotRead::File(words)) => Err(words),
            };
            match apply(shared, &source, &task, answer).await {
                Ok(again) => next = again,
                Err(e) => {
                    // The database's own light tells the person; the lines are read again at the next look.
                    tracing::warn!(event = "master.not_saved", file = %file_words(kind, task.file.segment), error = %e, "Could not save what was read");
                    shared.wake_health.notify_one();
                    all_answered = false;
                }
            }
        }
    }
    if all_answered {
        reached(shared, &source).await;
    }
}

/// Today's file of each segment, and each earlier one that was not read to the end (rule 9).
fn plan(state: &State, source: &Source, now: Timestamp) -> Vec<Task> {
    let today = ist_day(now);
    let mut tasks = Vec::new();
    let mut day = source.count_from;
    while day <= today {
        for &segment in &source.segments {
            let file = FileId { kind: source.kind, segment, day };
            let layouts = source.layouts(segment);
            let known = state.file(file);
            if layouts.is_empty() || (day < today && known.is_some_and(|known| known.progress.is_finished)) {
                continue;
            }
            let ask = match known.and_then(|known| known.again.as_ref()) {
                Some(again) if !is_due(again.looked_at, READ_AGAIN_EVERY, now) => continue,
                Some(again) => Ask::ReadAgain(again.compared.as_ref().map(|compared| compared.cursor)),
                None => {
                    let compared_at = known.and_then(|known| known.compared_at);
                    let everything = is_due(compared_at, COMPARE_EVERYTHING_EVERY, now);
                    let compare = if everything { Compare::Everything } else { Compare::Ends };
                    Ask::ReadOn(known.map(|known| known.progress.cursor).unwrap_or_default(), compare)
                }
            };
            tasks.push(Task { file, path: file_of_day(source.kind, segment, day), layouts, ask });
        }
        let Ok(next) = day.tomorrow() else { break };
        day = next;
    }
    tasks
}

/// Also after the PC's clock was set back.
fn is_due(last: Option<Timestamp>, every: SignedDuration, now: Timestamp) -> bool {
    last.is_none_or(|last| now < last || now.duration_since(last) >= every)
}

async fn ask(shared: &Arc<Shared>, source: &Source, task: &Task) -> Result<Answer, CannotRead> {
    let (folder, path, ask, day) = (source.folder().to_owned(), task.path.clone(), task.ask, task.file.day);
    let mut reading = tokio::task::spawn_blocking(move || match ask {
        Ask::ReadOn(cursor, compare) => {
            tail::look(&folder, &path, cursor, compare, start_of_day(day)).map(Answer::Look)
        }
        Ask::ReadAgain(compared) => read_all(&folder, &path, compared, day),
    });
    let answer = match tokio::time::timeout(ANSWER_TIME, &mut reading).await {
        Ok(answer) => answer,
        Err(_) => {
            lost(shared, source, "it does not answer").await;
            reading.await
        }
    };
    answer.unwrap_or_else(|e| Err(CannotRead::File(e.to_string())))
}

/// Every complete line with its number.
pub(super) type Lines = Vec<(u64, String)>;

/// The whole file; None when there is none.
pub(super) fn read_whole(
    folder: &std::path::Path,
    path: &std::path::Path,
    day: Date,
) -> Result<Option<(Lines, Cursor)>, CannotRead> {
    let (mut lines, mut cursor) = (Vec::new(), Cursor::default());
    loop {
        match tail::look(folder, path, cursor, Compare::Ends, start_of_day(day))? {
            Look::NoFile => return Ok(None),
            Look::WrittenAgain => (lines, cursor) = (Vec::new(), Cursor::default()),
            Look::Lines(new) => {
                lines.extend(new.lines);
                cursor = new.cursor;
                if !new.more {
                    return Ok(Some((lines, cursor)));
                }
            }
        }
    }
}

/// The whole new file, unless it is still the one compared before.
fn read_all(
    folder: &std::path::Path,
    path: &std::path::Path,
    compared: Option<Cursor>,
    day: Date,
) -> Result<Answer, CannotRead> {
    if let Some(cursor) = compared
        && let Look::Lines(new) = tail::look(folder, path, cursor, Compare::Everything, start_of_day(day))?
        && new.cursor == cursor
    {
        return Ok(Answer::Unchanged);
    }
    Ok(match read_whole(folder, path, day)? {
        Some((lines, cursor)) => Answer::All(lines, cursor),
        None => Answer::Look(Look::NoFile),
    })
}

/// Saves and counts what was read. Gives the task to go on with when the file has more.
async fn apply(
    shared: &Shared,
    source: &Source,
    task: &Task,
    answer: Result<Answer, String>,
) -> Result<Option<Task>, sqlx::Error> {
    let mut state = shared.state.lock().await;
    // A person changed the settings meanwhile: what was read with the old ones is left out.
    if state.sources.get(&task.file.kind).is_none_or(|running| running.source != *source) {
        return Ok(None);
    }
    let now = shared.clock.now();
    let status = match &answer {
        Err(words) => Status::CannotOpen(words.clone()),
        Ok(Answer::Look(Look::NoFile)) => Status::NoFile,
        Ok(_) => Status::Read,
    };
    if let Some(known) = state.file_mut(task.file)
        && known.status != status
    {
        if let Status::CannotOpen(words) = &status {
            tracing::warn!(event = "master.cannot_open", file = %file_words(task.file.kind, task.file.segment), day = %task.file.day, problem = %words, "A trade file cannot be opened");
        }
        known.status = status;
        shared.bus.publish(EngineEvent::MasterChanged);
    }
    if let Some(known) = state.file_mut(task.file) {
        match (&task.ask, &mut known.again) {
            (Ask::ReadAgain(_), Some(again)) => again.looked_at = Some(now),
            (Ask::ReadOn(_, Compare::Everything), _) => known.compared_at = Some(now),
            _ => {}
        }
    }
    match answer {
        Err(_) => Ok(None),
        Ok(Answer::Unchanged) => settle(shared, &mut state, source, task.file, now).await.map(|()| None),
        Ok(Answer::Look(Look::NoFile)) => no_file(shared, &mut state, source, task.file, now).await.map(|()| None),
        Ok(Answer::Look(Look::WrittenAgain)) => {
            if let Some(known) = state.file_mut(task.file) {
                known.again = Some(Again::new(now));
            }
            tracing::warn!(event = "master.written_again", file = %file_words(task.file.kind, task.file.segment), day = %task.file.day, "A trade file was written again");
            shared.bus.publish(EngineEvent::MasterChanged);
            Ok(None)
        }
        Ok(Answer::Look(Look::Lines(new))) => read_on(shared, &mut state, source, task, new, now).await,
        Ok(Answer::All(lines, cursor)) => {
            let new_file = Parsed::of(lines, task.file, &task.layouts, &source.account, now, &state.listed);
            compare(&mut state, task.file, new_file, cursor, now);
            settle(shared, &mut state, source, task.file, now).await.map(|()| None)
        }
    }
}

/// An earlier day without a file: reported once when the exchanges traded, then not looked for again.
async fn no_file(
    shared: &Shared,
    state: &mut State,
    source: &Source,
    file: FileId,
    now: Timestamp,
) -> Result<(), sqlx::Error> {
    let Some(known) = state.file(file).filter(|_| file.day < ist_day(now)) else { return Ok(()) };
    let progress = Progress { is_finished: true, ..known.progress };
    let mut tx = shared.pool.begin().await?;
    if shared.days.is_trading_day(file.day) && progress.cursor == Cursor::default() {
        let line = NewLine {
            line: None,
            text: None,
            reason: format!("There is no file of {}", file.day.strftime("%-d %b %Y")),
            same_as: Some("no file".to_owned()),
        };
        store::save_line(&mut tx, file, source.count_no, &line, now).await?;
    }
    store::save_file(&mut tx, file, source.count_no, &progress, now).await?;
    let new_lines = store::new_lines(&mut *tx, file.kind, source.count_no).await?;
    tx.commit().await?;
    finish(state, file, progress, new_lines);
    if let Some(known) = state.file_mut(file) {
        // Written again, then gone: what was counted stays, and there is nothing left to compare.
        known.again = None;
    }
    shared.bus.publish(EngineEvent::MasterChanged);
    Ok(())
}

fn finish(state: &mut State, file: FileId, progress: Progress, new_lines: BTreeMap<Segment, store::Unseen>) {
    if let Some(known) = state.file_mut(file) {
        known.progress = progress;
    }
    if let Some(running) = state.sources.get_mut(&file.kind) {
        running.new_lines = new_lines;
    }
}

async fn read_on(
    shared: &Shared,
    state: &mut State,
    source: &Source,
    task: &Task,
    new: NewLines,
    now: Timestamp,
) -> Result<Option<Task>, sqlx::Error> {
    let file = task.file;
    let before = state.file(file).map(|known| known.progress).unwrap_or_default();
    let mut parsed = Parsed::of(new.lines, file, &task.layouts, &source.account, now, &state.listed);
    parsed.without_repeats(state.book.of_file(file));
    let progress = Progress {
        cursor: new.cursor,
        other_lines: before.other_lines + parsed.other_lines,
        is_finished: file.day < ist_day(now) && !new.more,
    };
    if progress == before {
        return Ok(None);
    }
    let mut tx = shared.pool.begin().await?;
    store::save_trades(&mut tx, state.master.id, file, source, &mut parsed.trades).await?;
    for line in &parsed.not_read {
        store::save_line(&mut tx, file, source.count_no, line, now).await?;
    }
    store::save_file(&mut tx, file, source.count_no, &progress, now).await?;
    let new_lines = store::new_lines(&mut *tx, file.kind, source.count_no).await?;
    tx.commit().await?;
    let (trades, not_read) = (parsed.trades.len(), parsed.not_read.len());
    finish(state, file, progress, new_lines);
    state.book.add(file, parsed.trades);
    shared.new_trades.notify_one();
    if trades > 0 || not_read > 0 {
        tracing::info!(event = "master.read", file = %file_words(file.kind, file.segment), day = %file.day, trades, not_read, "Read trades of the master");
    }
    shared.bus.publish(EngineEvent::MasterChanged);
    let more = new.more.then(|| Task { ask: Ask::ReadOn(progress.cursor, Compare::Ends), ..task.clone() });
    Ok(more)
}

/// Reads the lines again that name a contract without its expiry day, now that the day's contract list is loaded (rule
/// 23 of part 4). A trade found this way counts, and its entry in "Lines not read" goes.
pub(super) async fn read_named_again(shared: &Shared, state: &mut State) -> Result<(), sqlx::Error> {
    let sources: Vec<Source> = state.sources.values().map(|running| running.source.clone()).collect();
    for source in sources {
        for (file, lines) in store::named_lines(&shared.pool, source.kind, source.count_no).await? {
            let (ids, texts): (Vec<i64>, Vec<_>) =
                lines.into_iter().map(|line| (line.id, (line.no, line.text))).unzip();
            let ids: BTreeMap<u64, i64> = texts.iter().map(|(no, _)| *no).zip(ids).collect();
            let now = shared.clock.now();
            let mut parsed =
                Parsed::of(texts, file, &source.layouts(file.segment), &source.account, now, &state.listed);
            let found: Vec<i64> = parsed.trades.iter().filter_map(|trade| ids.get(&trade.line).copied()).collect();
            if found.is_empty() {
                continue;
            }
            parsed.without_repeats(state.book.of_file(file));
            let mut tx = shared.pool.begin().await?;
            store::save_trades(&mut tx, state.master.id, file, &source, &mut parsed.trades).await?;
            store::delete_lines(&mut tx, &found).await?;
            let new_lines = store::new_lines(&mut *tx, file.kind, source.count_no).await?;
            tx.commit().await?;
            tracing::info!(event = "master.named_contracts_found", file = %file_words(file.kind, file.segment), day = %file.day, trades = found.len(), "Read trades whose contract has no expiry day");
            state.book.add(file, parsed.trades);
            shared.new_trades.notify_one();
            if let Some(running) = state.sources.get_mut(&file.kind) {
                running.new_lines = new_lines;
            }
            if let Some(again) = state.file_mut(file).and_then(|known| known.again.as_mut()) {
                // The new file was compared without these trades.
                again.compared = None;
            }
        }
    }
    shared.bus.publish(EngineEvent::MasterChanged);
    Ok(())
}

/// Compares the whole new file with what was counted.
fn compare(state: &mut State, file: FileId, mut new_file: Parsed, cursor: Cursor, now: Timestamp) {
    new_file.without_repeats(&[]);
    let before = state.book.of_file(file);
    let trades_before = before.len();
    let recount = recount(&plain(before), &plain(&new_file.trades));
    let Some(again) = state.file_mut(file).and_then(|known| known.again.as_mut()) else { return };
    // The same differences keep their number, so a person can decide while the file grows.
    let id = again.asked().filter(|(_, shown)| shown.recount.differences == recount.differences).map(|(id, _)| id);
    again.changed_at = now;
    again.compared = Some(Compared { id, recount, trades_before, new_file, cursor });
}

/// Rule 14: a new file that holds every trade goes on at once. One with the same positions but without some trades may
/// be half written, so it goes on only after it stayed as it is. With other positions a person decides, after the file
/// had its time to be complete.
async fn settle(
    shared: &Shared,
    state: &mut State,
    source: &Source,
    file: FileId,
    now: Timestamp,
) -> Result<(), sqlx::Error> {
    let (next_id, master) = (state.next_id + 1, state.master.clone());
    let Some(again) = state.file_mut(file).and_then(|known| known.again.as_mut()) else { return Ok(()) };
    let Some(compared) = again.compared.as_mut() else { return Ok(()) };
    let is_quiet = now.duration_since(again.changed_at) >= TIME_TO_COMPLETE;
    let had_its_time = now.duration_since(again.since) >= TIME_TO_COMPLETE;
    let differences = compared.recount.differences.len();
    let name = file_words(file.kind, file.segment);
    let trace_id = Uuid::new_v4();
    let written_again = |details: String| {
        Action::done(now, Who::System, ActionCode::MasterFileWrittenAgain, master.says(&details), trace_id)
    };
    if compared.recount.is_complete || (differences == 0 && is_quiet) {
        let action = written_again(format!("{name}: the positions are the same, reading goes on"));
        let Some(compared) = again.compared.take() else { return Ok(()) };
        let accepted = accept(shared, state, source, file, &compared, Choice::EarlierCount, &action).await;
        if accepted.is_err()
            && let Some(again) = state.file_mut(file).and_then(|known| known.again.as_mut())
        {
            again.compared = Some(compared);
        }
        return accepted;
    }
    if differences == 0 || !had_its_time || compared.id.is_some() {
        return Ok(());
    }
    if !again.is_recorded {
        let positions = if differences == 1 { "position is" } else { "positions are" };
        let action = written_again(format!("{name}: {differences} {positions} different, waiting for a person"));
        actions::save(&mut *shared.pool.acquire().await?, &action).await?;
        shared.bus.publish(EngineEvent::ActionsChanged);
        again.is_recorded = true;
    }
    compared.id = Some(next_id);
    state.next_id = next_id;
    shared.bus.publish(EngineEvent::MasterChanged);
    Ok(())
}

/// Which count of a file that was written again is right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    NewFile,
    EarlierCount,
}

/// Goes on with the new file: from what it holds, or from the earlier count and only its newer trades.
pub(super) async fn accept(
    shared: &Shared,
    state: &mut State,
    source: &Source,
    file: FileId,
    compared: &Compared,
    choice: Choice,
    action: &Action,
) -> Result<(), sqlx::Error> {
    let new_file = &compared.new_file;
    let mut trades: Vec<BookTrade> = match choice {
        // Rule 16 of part 5: a new count is no trade, so nobody mirrors it.
        Choice::NewFile => {
            new_file.trades.iter().map(|trade| BookTrade { is_passed_on: true, ..trade.clone() }).collect()
        }
        Choice::EarlierCount => compared.recount.newer.iter().map(|&at| new_file.trades[at].clone()).collect(),
    };
    let progress = Progress {
        cursor: compared.cursor,
        other_lines: new_file.other_lines,
        is_finished: file.day < ist_day(action.at),
    };
    let recounted: Vec<TradedContract> =
        compared.recount.differences.iter().map(|difference| difference.contract.clone()).collect();
    let mut tx = shared.pool.begin().await?;
    if choice == Choice::NewFile {
        store::withdraw_trades(&mut tx, file, source.count_no, action.at).await?;
        mirroring::store::only_smaller(&mut tx, state.master.id, &recounted).await?;
    }
    store::save_trades(&mut tx, state.master.id, file, source, &mut trades).await?;
    let known_lines = store::line_texts(&mut *tx, file, source.count_no).await?;
    for line in
        new_file.not_read.iter().filter(|line| line.text.as_ref().is_none_or(|text| !known_lines.contains(text)))
    {
        store::save_line(&mut tx, file, source.count_no, line, action.at).await?;
    }
    store::save_file(&mut tx, file, source.count_no, &progress, action.at).await?;
    actions::save(&mut tx, action).await?;
    let new_lines = store::new_lines(&mut *tx, file.kind, source.count_no).await?;
    tx.commit().await?;
    finish(state, file, progress, new_lines);
    match choice {
        Choice::NewFile => {
            state.book.replace(file, trades);
            state.recounted.extend(recounted);
        }
        Choice::EarlierCount => state.book.add(file, trades),
    }
    if let Some(known) = state.file_mut(file) {
        known.again = None;
    }
    shared.new_trades.notify_one();
    shared.bus.publish(EngineEvent::MasterChanged);
    shared.bus.publish(EngineEvent::ActionsChanged);
    Ok(())
}

/// The folder does not answer (rule 12). Written to the record once, when it starts.
async fn lost(shared: &Shared, source: &Source, words: &str) {
    let now = shared.clock.now();
    let master = {
        let mut state = shared.state.lock().await;
        let Some(running) = state.sources.get_mut(&source.kind).filter(|running| running.source == *source) else {
            return;
        };
        if running.unreachable.is_some() {
            return;
        }
        running.unreachable = Some(Unreachable { since: now, words: words.to_owned() });
        state.master.clone()
    };
    tracing::warn!(
        event = "master.folder_lost",
        files = source.kind.words(),
        problem = words,
        "The folder of the master's files cannot be reached"
    );
    shared.bus.publish(EngineEvent::MasterChanged);
    let details = format!("{} files: {words}", source.kind.words());
    record(shared, Action::done(now, Who::System, ActionCode::MasterFolderLost, master.says(&details), Uuid::new_v4()))
        .await;
}

/// Everything was read.
async fn reached(shared: &Shared, source: &Source) {
    let now = shared.clock.now();
    let (was_lost, master) = {
        let mut state = shared.state.lock().await;
        let Some(running) = state.sources.get_mut(&source.kind).filter(|running| running.source == *source) else {
            return;
        };
        running.last_read_at = Some(now);
        (running.unreachable.take(), state.master.clone())
    };
    if let Some(lost) = was_lost {
        tracing::info!(
            event = "master.folder_back",
            files = source.kind.words(),
            "The folder of the master's files answers again"
        );
        shared.bus.publish(EngineEvent::MasterChanged);
        let since = domain::ist::hour_and_minute(lost.since);
        let details = format!("{} files, lost since {since} IST; what was missed is read", source.kind.words());
        record(
            shared,
            Action::done(now, Who::System, ActionCode::MasterFolderBack, master.says(&details), Uuid::new_v4()),
        )
        .await;
    }
}

pub(super) async fn record(shared: &Shared, action: Action) {
    let saved = async { actions::save(&mut *shared.pool.acquire().await?, &action).await };
    match saved.await {
        Ok(()) => shared.bus.publish(EngineEvent::ActionsChanged),
        Err(e) => {
            tracing::error!(event = "actions.not_saved", trace_id = %action.trace_id.simple(), error = %e, "Could not save an action of the app");
        }
    }
}
