//! The client list as an Excel file (part 9; the rule numbers in this module are its numbers). A file is checked row by
//! row first, with the rules of the form of one client and the broker's word about new codes. Then all of it is saved, or
//! nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use domain::accounts::Account;
use domain::ist::ist_day;
use domain::mirroring::{Product, Rounding, Segment};
use domain::rights::Permission;
use jiff::Timestamp;
use rust_decimal::Decimal;
use serde::Serialize;
use uuid::Uuid;

use super::forms::{ClientDraft, RoundingChoice, SizeKind};
use super::list_file::{self, Column, Named, ReadList, ReadRow, products_words, yes_no};
use super::state::{OpenList, SavedClient, State};
use super::view::size_words;
use super::{Accounts, Names, may_be_client, store, tested, visible_client};
use crate::access::{Person, SessionId};
use crate::actions::{self, Action, ActionCode};
use crate::excel;
use crate::market_data::view::grouped;
use crate::problem::Problem;

/// A list of 5,000 clients is far smaller than this.
const FILE_MAX: u64 = 20 * 1024 * 1024;

/// What a row of the file would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RowKind {
    New,
    Changed,
    Same,
    Fault,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListRow {
    /// As Excel counts it.
    pub number: u32,
    pub name: String,
    /// The code, or "PRO".
    pub account: String,
    pub kind: RowKind,
    /// What changes, how a new client starts, or each fault with its cell.
    pub details: Vec<String>,
}

/// What the file would do. The page writes the sentences around it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListCheck {
    /// Sent back with Save; None when there is a fault or nothing to save.
    pub id: Option<Uuid>,
    pub file: String,
    pub read_at: Timestamp,
    pub rows: Vec<ListRow>,
    /// How many codes the broker confirmed, for new clients and for those with another log in.
    pub confirmed: usize,
    /// The clients that are not in the file and stay as they are.
    pub not_in_file: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ListSaved {
    pub added: usize,
    pub changed: usize,
}

/// A list without a fault, as it was shown.
#[derive(Debug, Clone)]
pub(super) struct CheckedList {
    id: Uuid,
    file: String,
    /// The version that each changed client had; None for a new one.
    clients: Vec<(Option<i64>, SavedClient)>,
    /// The number and version of each client that the file leaves as it is.
    same: Vec<(i64, i64)>,
}

/// The faults of one row.
type Faults = Vec<(Column, String)>;

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// Whether the person still waits for this check.
fn is_wanted(state: &State, session: SessionId, id: Uuid) -> bool {
    state.lists.get(&session).is_some_and(|list| list.is_checking(id))
}

fn not_a_list(words: String) -> Problem {
    Problem::new(422, "client_list.not_read", words, Uuid::new_v4())
}

impl Accounts {
    /// The name that the file window suggests.
    pub fn list_name(&self, is_empty: bool) -> String {
        if is_empty {
            return "clients to fill in.xlsx".to_owned();
        }
        format!("clients {}.xlsx", ist_day(self.commands().clock.now()))
    }

    /// Rule 9: every client with every setting, never a key.
    pub async fn save_list(&self, session: SessionId, path: &Path) -> Result<(), Problem> {
        self.write_list(session, path, false).await
    }

    /// The same file without a client, to fill in.
    pub async fn save_empty_list(&self, session: SessionId, path: &Path) -> Result<(), Problem> {
        self.write_list(session, path, true).await
    }

    async fn write_list(&self, session: SessionId, path: &Path, is_empty: bool) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::SeePages, ActionCode::ClientListSaved).await?;
        let (clients, names) = {
            let state = self.shared.state.lock().await;
            let clients = state.clients.values().filter(|_| !is_empty).cloned().collect::<Vec<_>>();
            (clients, self.names(&mut *self.acquire().await?, &state).await?)
        };
        let named = clients.iter().map(|client| Named {
            client,
            log_in: names.log_in(client.log_in_id),
            master: names.master(client.master_id).unwrap_or_default(),
        });
        let made = list_file::made(&named.collect::<Vec<_>>());
        let file = file_name(path);
        let details =
            if is_empty { format!("An empty list, {file}") } else { format!("{}, {file}", many(clients.len())) };
        let (now, code) = (self.commands().clock.now(), ActionCode::ClientListSaved);
        let action = Action::done(now, (&person).into(), code, details, Uuid::new_v4());
        let bytes = excel::bytes(made).await?;
        self.commands().save_file(&action, path, excel::write(bytes, path)).await
    }

    /// Rule 10: what each row would do. Asks the broker about codes that are new; nothing is saved.
    pub async fn check_list(&self, session: SessionId, path: &Path) -> Result<ListCheck, Problem> {
        let person = self.commands().gate(session, Permission::ChangeSettings, ActionCode::ClientListLoaded).await?;
        let id = Uuid::new_v4();
        let (clients, names) = {
            let mut state = self.shared.state.lock().await;
            // The lists of people who are logged out by now go too.
            state.lists.retain(|session, _| self.commands().access.person(*session).is_ok());
            state.lists.insert(session, OpenList::Checking(id));
            (state.clients.clone(), self.names(&mut *self.acquire().await?, &state).await?)
        };
        let file = file_name(path);
        let read = read_file(path).await?;
        let read_at = self.commands().clock.now();
        let mut check = Check { person: &person, clients, names, seen: BTreeMap::new(), silent: BTreeMap::new() };
        let mut list = CheckedList { id, file: file.clone(), clients: Vec::new(), same: Vec::new() };
        let (mut rows, mut in_file, mut confirmed) = (Vec::new(), BTreeSet::new(), 0);
        for row in &read.rows {
            // A new code takes the broker a second or more, so a check that nobody waits for ends here.
            if !is_wanted(&*self.shared.state.lock().await, session, id) {
                return Err(not_wanted());
            }
            let checked = self.check_row(row, &mut check).await?;
            let (name, account) = match &checked {
                Ok(checked) => (checked.client.name.clone(), checked.client.account.to_string()),
                Err(_) => (shown(row, Column::Name), account_shown(row)),
            };
            let (kind, details) = match checked {
                Err(faults) => (RowKind::Fault, faults_words(&read, row, faults)),
                Ok(Checked { client, before, is_confirmed }) => {
                    confirmed += usize::from(is_confirmed);
                    in_file.extend(before.as_ref().map(|before| before.id));
                    let details = match &before {
                        Some(before) => changes(before, &client, &check.names),
                        None => starts(&client, &check.names),
                    };
                    match before {
                        Some(before) if details.is_empty() => {
                            list.same.push((before.id, before.version));
                            (RowKind::Same, details)
                        }
                        Some(before) => {
                            list.clients.push((Some(before.version), client));
                            (RowKind::Changed, details)
                        }
                        None => {
                            list.clients.push((None, client));
                            (RowKind::New, details)
                        }
                    }
                }
            };
            rows.push(ListRow { number: row.number, name, account, kind, details });
        }
        let can_save = rows.iter().all(|row| row.kind != RowKind::Fault) && !list.clients.is_empty();
        let mut state = self.shared.state.lock().await;
        if !is_wanted(&state, session, id) {
            return Err(not_wanted());
        }
        state.lists.remove(&session);
        if can_save {
            state.lists.insert(session, OpenList::Checked(list));
        }
        drop(state);
        let not_in_file = check.clients.into_values().filter(|client| !in_file.contains(&client.id));
        let not_in_file = not_in_file.map(|client| client.name).collect();
        Ok(ListCheck { id: can_save.then_some(id), file, read_at, rows, confirmed, not_in_file })
    }

    /// The window with the list was closed: a check that still runs stops, and what it found is forgotten.
    pub async fn cancel_list(&self, session: SessionId) -> Result<(), Problem> {
        self.commands().access.allow(session, Permission::ChangeSettings)?;
        self.shared.state.lock().await.lists.remove(&session);
        Ok(())
    }

    /// Rule 12: saves the list that was shown, all of it or nothing.
    pub async fn load_list(&self, session: SessionId, id: Uuid) -> Result<ListSaved, Problem> {
        let person = self.commands().gate(session, Permission::ChangeSettings, ActionCode::ClientListLoaded).await?;
        let mut state = self.shared.state.lock().await;
        let list = match state.lists.get(&session) {
            Some(OpenList::Checked(list)) if list.id == id => list.clone(),
            _ => return Err(check_again()),
        };
        let seen = |id: i64, version: i64| state.clients.get(&id).filter(|client| client.version == version);
        if list.same.iter().any(|(id, version)| seen(*id, *version).is_none()) {
            return Err(check_again());
        }
        let mut found = Vec::new();
        for (version, mut client) in list.clients {
            let before = match version {
                None => None,
                Some(version) => Some(seen(client.id, version).ok_or_else(check_again)?.clone()),
            };
            let is_same_account = before.as_ref().is_some_and(|before| before.log_in_id == client.log_in_id);
            let tested = tested(&state, &client);
            if may_be_client(&state, &client).is_err()
                || !state.log_ins.contains_key(&client.log_in_id)
                || (!is_same_account && tested.is_none())
            {
                return Err(check_again());
            }
            if let Some(before) = before.as_ref()
                && (!is_same_account || before.master_id != client.master_id)
            {
                self.holds_nothing(before).await.map_err(or_check_again)?;
            }
            // The switch is not the file's business, so it is the one of now (rule 13).
            client.settings.is_on = before.as_ref().is_some_and(|before| before.settings.is_on);
            found.push((before, client, tested.flatten().filter(|_| !is_same_account)));
        }
        let saved = ListSaved {
            added: found.iter().filter(|(before, ..)| before.is_none()).count(),
            changed: found.iter().filter(|(before, ..)| before.is_some()).count(),
        };
        let written = self.write_all(&state, &person, &list.file, found, saved).await?;
        for (client, funds) in written {
            if let Some(funds) = funds {
                state.funds.insert(client.id, funds);
                state.funds_refused.remove(&client.id);
            }
            state.clients.insert(client.id, client);
        }
        state.lists.remove(&session);
        drop(state);
        self.saved();
        Ok(saved)
    }

    async fn write_all<F>(
        &self,
        state: &State,
        person: &Person,
        file: &str,
        clients: Vec<(Option<SavedClient>, SavedClient, F)>,
        saved: ListSaved,
    ) -> Result<Vec<(SavedClient, F)>, Problem> {
        let (now, trace_id) = (self.commands().clock.now(), Uuid::new_v4());
        let database = |e: sqlx::Error| self.commands().database_problem(&e);
        let mut tx = self.commands().pool.begin().await.map_err(database)?;
        store::lock_codes(&mut tx).await.map_err(database)?;
        let names = self.names(&mut tx, state).await?;
        let visible = |client: &SavedClient| visible_client(client, &names);
        let mut written = Vec::new();
        for (before, mut client, funds) in clients {
            self.not_the_master(&mut tx, &client.account).await.map_err(or_check_again)?;
            if client.master_id.is_some_and(|id| names.master(Some(id)).is_none()) {
                return Err(check_again());
            }
            let code = if before.is_some() { ActionCode::ClientChanged } else { ActionCode::ClientAdded };
            let action = Action::done(now, person.into(), code, client.words(), trace_id)
                .values(before.as_ref().map(visible), Some(visible(&client)));
            client.id = store::save_client(&mut tx, &client, &person.user_id, now).await.map_err(database)?;
            actions::save(&mut tx, &action).await.map_err(database)?;
            written.push((client, funds));
        }
        let details = format!("{} new, {} changed, from {file}", saved.added, saved.changed);
        let action = Action::done(now, person.into(), ActionCode::ClientListLoaded, details, trace_id);
        actions::save(&mut tx, &action).await.map_err(database)?;
        tx.commit().await.map_err(database)?;
        Ok(written)
    }

    /// One row with the rules of the form of a client (rule 11). `Err` outside is a trouble of the app itself.
    async fn check_row(&self, row: &ReadRow, check: &mut Check<'_>) -> Result<Result<Checked, Faults>, Problem> {
        let draft = match draft_of(row, &check.names) {
            Ok(draft) => draft,
            Err(faults) => return Ok(Err(faults)),
        };
        let account = Account::parse(draft.is_pro, &draft.code).ok();
        let is_it = |client: &&SavedClient| {
            Some(&client.account) == account.as_ref() && (!draft.is_pro || client.log_in_id == draft.log_in_id)
        };
        let before = check.clients.values().find(is_it).cloned();
        let draft = ClientDraft {
            id: before.as_ref().map(|before| before.id),
            version: before.as_ref().map(|before| before.version),
            ..draft
        };
        let client = match draft.check(before.as_ref().is_some_and(|before| before.settings.is_on)) {
            Ok(client) => client,
            Err(problem) => return Ok(Err(marked(problem, Column::Name)?)),
        };
        // A dealer's own account is one client for each log in.
        let key = if draft.is_pro { format!("PRO {}", client.log_in_id) } else { client.account.to_string() };
        if let Some(first) = check.seen.insert(key, row.number) {
            let column = if draft.is_pro { Column::LogIn } else { Column::Code };
            return Ok(Err(vec![(column, format!("This client is already in row {first}."))]));
        }
        let is_same_log_in = before.as_ref().is_some_and(|before| before.log_in_id == client.log_in_id);
        if let Some(before) = &before
            && (!is_same_log_in || before.master_id != client.master_id)
            && let Err(problem) = self.holds_nothing(before).await
        {
            return Ok(Err(marked(problem, if is_same_log_in { Column::Master } else { Column::LogIn })?));
        }
        if !is_same_log_in && let Err(faults) = self.confirm(&client, check).await? {
            return Ok(Err(faults));
        }
        Ok(Ok(Checked { client, before, is_confirmed: !is_same_log_in }))
    }

    /// The broker's word that the account belongs to the log in. A test that worked with the same key counts too.
    async fn confirm(&self, client: &SavedClient, check: &mut Check<'_>) -> Result<Result<(), Faults>, Problem> {
        if let Some(words) = check.silent.get(&client.log_in_id) {
            return Ok(Err(vec![(Column::LogIn, words.clone())]));
        }
        let is_tested = tested(&*self.shared.state.lock().await, client).is_some();
        let answer = if is_tested {
            self.not_the_master(&mut *self.acquire().await?, &client.account).await
        } else {
            self.ask_broker(check.person, client).await.map(drop)
        };
        let Err(problem) = answer else { return Ok(Ok(())) };
        let faults = marked(problem, Column::Code)?;
        // The other rows of a log in that is out or does not answer need not wait for the same silence.
        let silence = faults.iter().find(|(column, _)| *column == Column::LogIn);
        check.silent.extend(silence.map(|(_, words)| (client.log_in_id, words.clone())));
        Ok(Err(faults))
    }
}

/// What a check knows and has seen so far.
struct Check<'a> {
    person: &'a Person,
    /// As they were when the check began.
    clients: BTreeMap<i64, SavedClient>,
    names: Names,
    /// The row that first named each client.
    seen: BTreeMap<String, u32>,
    /// The log ins that did not answer, with the words about it.
    silent: BTreeMap<i64, String>,
}

struct Checked {
    client: SavedClient,
    before: Option<SavedClient>,
    is_confirmed: bool,
}

fn check_again() -> Problem {
    let words = "The clients, their log ins or masters changed since the file was read. Choose the file again.";
    Problem::new(409, "client_list.check_again", words, Uuid::new_v4())
}

/// What a person can put right by looking again; a database that does not answer keeps its own words.
fn or_check_again(problem: Problem) -> Problem {
    if is_own_trouble(&problem) { problem } else { check_again() }
}

fn is_own_trouble(problem: &Problem) -> bool {
    problem.status >= 500
}

fn not_wanted() -> Problem {
    Problem::new(409, "client_list.not_wanted", "This check was stopped.", Uuid::new_v4())
}

async fn read_file(path: &Path) -> Result<ReadList, Problem> {
    let path = path.to_owned();
    let read = tokio::task::spawn_blocking(move || {
        let unreadable = |e: std::io::Error| format!("The file cannot be read: {e}.");
        if std::fs::metadata(&path).map_err(unreadable)?.len() > FILE_MAX {
            return Err("This file is too large for a client list. Is it the right one?".to_owned());
        }
        list_file::read(std::fs::read(&path).map_err(unreadable)?)
    });
    read.await.unwrap_or_else(|e| Err(format!("The file cannot be read: {e}."))).map_err(not_a_list)
}

fn many(clients: usize) -> String {
    if clients == 1 { "1 client".to_owned() } else { format!("{clients} clients") }
}

fn shown(row: &ReadRow, column: Column) -> String {
    row.text(column).unwrap_or_default().to_owned()
}

fn account_shown(row: &ReadRow) -> String {
    let code = shown(row, Column::Code);
    if code.is_empty() && is_yes(&shown(row, Column::Pro)) == Some(true) { "PRO".to_owned() } else { code }
}

fn is_yes(text: &str) -> Option<bool> {
    match text.to_lowercase().as_str() {
        "yes" | "y" => Some(true),
        "no" | "n" | "" => Some(false),
        _ => None,
    }
}

fn find(names: &BTreeMap<i64, String>, typed: &str) -> Option<i64> {
    let typed = typed.to_lowercase();
    names.iter().find(|(_, name)| name.to_lowercase() == typed).map(|(id, _)| *id)
}

/// The form of a client as the row fills it in. The number and the version come later.
fn draft_of(row: &ReadRow, names: &Names) -> Result<ClientDraft, Faults> {
    let mut faults: Faults = Vec::new();
    let mut cells = BTreeMap::new();
    for column in Column::ALL {
        match row.text(column) {
            Ok(text) => {
                cells.insert(column, text);
            }
            Err(words) => faults.push((column, words.to_owned())),
        }
    }
    let cell = |column: Column| cells.get(&column).copied().unwrap_or_default();
    let mut wrong = |column: Column, words: String| {
        // The words of the cell itself come first.
        if faults.iter().all(|(known, _)| *known != column) {
            faults.push((column, words));
        }
    };
    let mut yes = |column: Column| {
        let answer = is_yes(cell(column));
        if answer.is_none() {
            wrong(column, "Write yes or no.".into());
        }
        answer.unwrap_or_default()
    };
    let (is_pro, at_least_one_lot) = (yes(Column::Pro), yes(Column::OneLot));
    let segments = Segment::ALL.into_iter().filter(|segment| yes(Column::Segment(*segment))).collect();
    if is_pro && !cell(Column::Code).is_empty() {
        wrong(Column::Code, "A PRO account has no code. Empty this cell, or write no under PRO.".into());
    }
    let log_in_id = find(&names.log_ins, cell(Column::LogIn));
    if log_in_id.is_none() {
        let there = names.log_ins.values().cloned().collect::<Vec<_>>().join(", ");
        wrong(Column::LogIn, format!("Write the name of an XTS log in: {there}."));
    }
    let master_id = find(&names.masters, cell(Column::Master));
    if master_id.is_none() && !cell(Column::Master).is_empty() {
        let there = names.masters.values().cloned().collect::<Vec<_>>().join(", ");
        let there = if there.is_empty() { "There is none yet".to_owned() } else { format!("There is {there}") };
        wrong(Column::Master, format!("No master has this name. {there}."));
    }
    let size_kind = match cell(Column::SizeIs).to_lowercase().as_str() {
        "times" => SizeKind::Times,
        "lots" => SizeKind::FixedLots,
        _ => {
            wrong(Column::SizeIs, "Write times or lots.".into());
            SizeKind::Times
        }
    };
    let rounding = match cell(Column::Rounding).to_lowercase().as_str() {
        "down" => RoundingChoice::Down,
        "nearest" => RoundingChoice::Nearest,
        _ => {
            wrong(Column::Rounding, "Write down or nearest.".into());
            RoundingChoice::Down
        }
    };
    let mut products = BTreeSet::new();
    for typed in cell(Column::Products).split([',', ';', '/', '+', ' ']).filter(|typed| !typed.is_empty()) {
        match product(typed) {
            Some(product) => {
                products.insert(product);
            }
            None => wrong(Column::Products, "Write NRML, MIS or CNC, with a comma between them.".into()),
        }
    }
    let other_product = match cell(Column::TradeAs) {
        same if same.is_empty() || same.eq_ignore_ascii_case("same") => None,
        typed => {
            let product = product(typed);
            if product.is_none() {
                wrong(Column::TradeAs, "Write same, NRML, MIS or CNC.".into());
            }
            product
        }
    };
    let draft = ClientDraft {
        id: None,
        log_in_id: log_in_id.unwrap_or_default(),
        master_id,
        name: cell(Column::Name).to_owned(),
        is_pro,
        code: cell(Column::Code).to_owned(),
        size_kind,
        size: cell(Column::Size).to_owned(),
        rounding,
        at_least_one_lot,
        largest_position: cell(Column::LargestPosition).to_owned(),
        largest_order: cell(Column::LargestOrder).to_owned(),
        segments,
        products,
        other_product,
        low_funds: cell(Column::LowFunds).to_owned(),
        version: None,
    };
    if faults.is_empty() {
        return Ok(draft);
    }
    // All faults of a row are shown at once, also those that the form finds.
    if let Err(Ok(found)) = draft.check(false).map_err(|problem| marked(problem, Column::Name)) {
        for (column, words) in found {
            if faults.iter().all(|(known, _)| *known != column) {
                faults.push((column, words));
            }
        }
    }
    Err(faults)
}

fn product(typed: &str) -> Option<Product> {
    Product::ALL.into_iter().find(|product| product.words().eq_ignore_ascii_case(typed.trim()))
}

/// The marked fields of the form as faults of the cells they came from; `about` is the cell of a problem that marks
/// none. `Err` is a trouble of the app itself, such as a database that does not answer.
fn marked(problem: Problem, about: Column) -> Result<Faults, Problem> {
    if is_own_trouble(&problem) {
        return Err(problem);
    }
    let Some(extra) = problem.extra.filter(|extra| !extra.fields.is_empty()) else {
        return Ok(vec![(about, problem.detail)]);
    };
    let column = |field: &str| match field {
        "code" => Column::Code,
        "log_in_id" => Column::LogIn,
        "master_id" => Column::Master,
        "size" => Column::Size,
        "largest_position" => Column::LargestPosition,
        "largest_order" => Column::LargestOrder,
        "segments" => Column::Segment(Segment::NseFo),
        "products" => Column::Products,
        "other_product" => Column::TradeAs,
        "low_funds" => Column::LowFunds,
        _ => Column::Name,
    };
    Ok(extra.fields.iter().map(|(field, words)| (column(field), words.clone())).collect())
}

/// Such as "Cell G6 (7): Use a size from 0.25 to 5 with at most two decimals."
fn faults_words(list: &ReadList, row: &ReadRow, mut faults: Faults) -> Vec<String> {
    faults.sort_by_key(|(column, _)| *column);
    let words = faults.iter().map(|(column, words)| {
        let cell = list.cell(*column, row.number);
        match row.text(*column) {
            Ok(text) if !text.is_empty() => format!("Cell {cell} ({text}): {words}"),
            Ok(_) => format!("Cell {cell} is empty: {words}"),
            Err(_) => format!("Cell {cell}: {words}"),
        }
    });
    words.collect()
}

/// Such as "1.5x through Office dealer, under Desk A. Starts switched off.", and the limits, which are easily left out.
fn starts(client: &SavedClient, names: &Names) -> Vec<String> {
    let master =
        names.master(client.master_id).map_or("without a master yet".to_owned(), |name| format!("under {name}"));
    let (settings, log_in) = (&client.settings, names.log_in(client.log_in_id));
    let (position, order) = (units_words(settings.largest_position), units_words(settings.largest_order));
    vec![
        format!("{} through {log_in}, {master}. Starts switched off.", size_words(settings.size)),
        format!("Largest position: {position}. Largest order: {order}."),
    ]
}

fn units_words(units: Option<i64>) -> String {
    units.map_or_else(|| "no limit".to_owned(), |units| grouped(usize::try_from(units).unwrap_or_default()))
}

fn rupees_words(amount: Decimal) -> String {
    let whole = grouped(usize::try_from(amount.trunc().mantissa()).unwrap_or_default());
    let paise = format!("{:.2}", amount.fract());
    if amount.fract().is_zero() { format!("₹{whole}") } else { format!("₹{whole}{}", &paise[1..]) }
}

const fn rounding_words(rounding: Rounding) -> &'static str {
    match rounding {
        Rounding::Down => "down",
        Rounding::Nearest => "nearest",
    }
}

/// Such as "Size: 1x to 1.5x"; empty when the row changes nothing.
fn changes(before: &SavedClient, after: &SavedClient, names: &Names) -> Vec<String> {
    let said = |client: &SavedClient| -> Vec<(&'static str, String)> {
        let settings = &client.settings;
        let mut said = vec![
            ("Name", client.name.clone()),
            ("Log in", names.log_in(client.log_in_id).to_owned()),
            ("Master", names.master(client.master_id).unwrap_or("none").to_owned()),
            ("Size", size_words(settings.size)),
            ("Rounding", rounding_words(settings.rounding).to_owned()),
            ("One lot at least", yes_no(settings.at_least_one_lot).to_owned()),
        ];
        let segments = Segment::ALL.map(|segment| (segment.words(), yes_no(settings.segments.contains(&segment))));
        said.extend(segments.map(|(head, words)| (head, words.to_owned())));
        said.extend([
            ("Products", products_words(client, ", ")),
            ("Trade as", settings.other_product.map_or("same", Product::words).to_owned()),
            ("Largest position", units_words(settings.largest_position)),
            ("Largest order", units_words(settings.largest_order)),
            ("Low funds", rupees_words(client.low_funds)),
        ]);
        said
    };
    let pairs = said(before).into_iter().zip(said(after)).filter(|((_, before), (_, after))| before != after);
    pairs.map(|((head, before), (_, after))| format!("{head}: {before} to {after}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_are_written_as_on_the_page() {
        assert_eq!(rupees_words(Decimal::new(10_000, 0)), "₹10,000");
        assert_eq!(rupees_words(Decimal::new(12_345_675, 2)), "₹1,23,456.75");
        assert_eq!(rupees_words(Decimal::ZERO), "₹0");
        assert_eq!((units_words(Some(1950)), units_words(None)), ("1,950".into(), "no limit".into()));
    }
}
