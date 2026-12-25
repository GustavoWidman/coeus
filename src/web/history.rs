//! every job the fleet's machines remember, kept while a machine is out of
//! reach, and the orders those jobs belong to. a machine's view holds only its
//! newest finished jobs, so what it did before is asked of it once, and again
//! only when it finished more jobs unseen than a view holds.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

use super::{
    derive,
    jobs::Facts,
    view::{ActionView, CommitView, JobCard, JobStateView, OriginView, OutcomeView, SourceView},
};
use crate::common::model::{MachineView, OrderId, Timestamp};

/// a machine's place in the inventory
pub type Place = usize;

/// what every machine did and does, and the orders it adds up to. cheap to
/// clone, since every state published holds one
#[derive(Clone, Debug, Default)]
pub struct Past {
    /// in inventory order
    shelves: Vec<Arc<Shelf>>,
    index: Arc<Index>,
}

/// every machine's jobs by what they have in common
#[derive(Debug, Default)]
struct Index {
    /// the jobs that share an order, in inventory order, one for each machine
    orders: HashMap<u64, Vec<(Place, u64)>>,
    /// every order, newest first
    newest: Vec<(Timestamp, u64)>,
    /// the orders that deployed a ref, newest first
    deployed: BTreeMap<String, Vec<(Timestamp, u64)>>,
    /// the orders that deployed a commit, newest first
    placed: HashMap<String, Vec<(Timestamp, u64)>>,
    /// the jobs that took what an order deployed by following a ref
    caught_up: HashMap<u64, Vec<(Place, u64)>>,
    /// commits only ever built from refs nothing was deployed from, such as a
    /// branch that previews an update
    aside: BTreeSet<String>,
}

/// one machine's jobs, by id
#[derive(Clone, Debug, Default)]
struct Shelf {
    finished: BTreeMap<u64, Arc<JobCard>>,
    /// the running job and the one waiting
    live: BTreeMap<u64, Arc<JobCard>>,
    /// how many of its newest jobs the machine has to be asked for
    missing: Option<u32>,
}

/// what a report changed, which is what has to be derived again
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Change {
    #[default]
    Nothing,
    /// these jobs moved on, but no job came, ended or went
    Jobs(Vec<Arc<JobCard>>),
    /// jobs came, ended or went, so any deployment may differ
    Any,
}

impl Past {
    /// how many jobs a machine is asked for the first time
    pub const DEPTH: u32 = 500;

    pub fn new(machines: usize) -> Self {
        Self {
            shelves: vec![Arc::default(); machines],
            ..Self::default()
        }
    }

    /// takes in the jobs of a machine's view: `live` run or wait, `recent`
    /// are the newest finished ones, newest first
    pub fn report(&mut self, place: Place, live: Vec<JobCard>, recent: Vec<JobCard>) -> Change {
        let shelf = Arc::make_mut(&mut self.shelves[place]);
        shelf.look_for_gap(&recent);

        let live: BTreeMap<u64, Arc<JobCard>> = live
            .into_iter()
            .map(|job| (job.id, Arc::new(job)))
            .collect();
        let stayed = live.keys().eq(shelf.live.keys());
        let moved: Vec<Arc<JobCard>> = live
            .iter()
            .filter(|(id, job)| shelf.live.get(id) != Some(job))
            .map(|(_, job)| job.clone())
            .collect();
        let before = std::mem::replace(&mut shelf.live, live);
        let recent = recent.into_iter().map(|mut job| {
            if let Some(ran) = before.get(&job.id) {
                derive::carry(ran, &mut job);
            }
            job
        });

        let finished = shelf.keep(recent.collect());
        if finished || !stayed {
            self.index();
            return Change::Any;
        }
        match moved.is_empty() {
            true => Change::Nothing,
            false => Change::Jobs(moved),
        }
    }

    /// takes in what a machine answered when asked for its past
    pub fn remember(&mut self, place: Place, jobs: Vec<JobCard>) -> Change {
        let shelf = Arc::make_mut(&mut self.shelves[place]);
        shelf.missing = None;
        match shelf.keep(jobs) {
            true => {
                self.index();
                Change::Any
            }
            false => Change::Nothing,
        }
    }

    /// the machines whose past has a gap, and how many of its newest jobs
    /// close it
    pub fn missing(&self) -> impl Iterator<Item = (Place, u32)> {
        let shelves = self.shelves.iter().enumerate();
        shelves.filter_map(|(place, shelf)| Some((place, shelf.missing?)))
    }

    /// keeps what a job's log told, and says whether that is news
    pub fn learn(&mut self, place: Place, id: u64, facts: &Facts) -> bool {
        let shelf = Arc::make_mut(&mut self.shelves[place]);
        let job = match shelf.live.get_mut(&id) {
            Some(job) => job,
            None => match shelf.finished.get_mut(&id) {
                Some(job) => job,
                None => return false,
            },
        };
        let mut told = (**job).clone();
        derive::tell(&mut told, facts);
        let news = told != **job;
        if news {
            *job = Arc::new(told);
        }
        news
    }

    pub fn job(&self, place: Place, id: u64) -> Option<&Arc<JobCard>> {
        let shelf = self.shelves.get(place)?;
        shelf.live.get(&id).or_else(|| shelf.finished.get(&id))
    }

    /// a machine's finished jobs, newest first
    pub fn finished(&self, place: Place) -> impl Iterator<Item = &Arc<JobCard>> {
        self.shelves[place].finished.values().rev()
    }

    /// up to `limit` of a machine's finished jobs older than job `before`,
    /// newest first, and whether there are more
    pub fn page(
        &self,
        place: Place,
        before: Option<u64>,
        limit: usize,
    ) -> (Vec<Arc<JobCard>>, bool) {
        let older = self.shelves[place]
            .finished
            .range(..before.unwrap_or(u64::MAX))
            .rev();
        let mut jobs: Vec<Arc<JobCard>> =
            older.take(limit + 1).map(|(_, job)| job.clone()).collect();
        let more = jobs.len() > limit;
        jobs.truncate(limit);
        (jobs, more)
    }

    /// the source of the job that built the system `toplevel` for a machine.
    /// going back to a generation builds nothing, and neither does finding
    /// the machine up to date
    pub fn built(&self, place: Place, toplevel: &str) -> Option<&SourceView> {
        let built = |job: &&Arc<JobCard>| {
            job.toplevel.as_deref() == Some(toplevel)
                && deploys(job.action)
                && !matches!(job.source, SourceView::Generation { .. })
                && !matches!(
                    job.state,
                    JobStateView::Finished {
                        outcome: OutcomeView::UpToDate
                    }
                )
        };
        self.finished(place).find(built).map(|job| &job.source)
    }

    /// up to `limit` orders placed before `before`, newest first, and whether
    /// there are more. orders placed in the same instant stay on one page,
    /// since the next asks for what is older than that instant
    pub fn orders_page(&self, before: Option<Timestamp>, limit: usize) -> (Vec<u64>, bool) {
        let orders = self.orders();
        let from = before.map_or(0, |before| orders.partition_point(|(at, _)| *at >= before));
        let older = &orders[from..];
        let mut end = limit.min(older.len());
        while (1..older.len()).contains(&end) && older[end].0 == older[end - 1].0 {
            end += 1;
        }
        let page = older[..end].iter().map(|(_, order)| *order).collect();
        (page, end < older.len())
    }

    /// every order and when it was placed, newest first
    pub fn orders(&self) -> &[(Timestamp, u64)] {
        &self.index.newest
    }

    /// an order's jobs in inventory order, one for each machine
    pub fn ordered(&self, order: u64) -> impl Iterator<Item = (Place, &Arc<JobCard>)> {
        let jobs = self.index.orders.get(&order).map_or(&[][..], Vec::as_slice);
        jobs.iter()
            .filter_map(|(place, id)| Some((*place, self.job(*place, *id)?)))
    }

    /// the jobs that took what `order` deployed by following a ref, the
    /// newest of each machine. when a commit was ordered more than once, a
    /// job followed the last order placed before it
    pub fn caught_up(&self, order: u64) -> impl Iterator<Item = (Place, &Arc<JobCard>)> {
        let jobs = self.index.caught_up.get(&order);
        let jobs = jobs.map_or(&[][..], Vec::as_slice);
        jobs.iter()
            .filter_map(|(place, id)| Some((*place, self.job(*place, *id)?)))
    }

    /// whether commit `rev` was not ordered again after `order`
    pub fn is_last(&self, rev: &str, order: u64) -> bool {
        let last = self.index.placed.get(rev).and_then(|orders| orders.first());
        last.is_none_or(|(_, last)| *last == order)
    }

    /// whether an order other than `order` brought a machine to commit `rev`
    pub fn brought(&self, place: Place, rev: &str, order: u64) -> bool {
        let order = OrderId(order).to_string();
        self.finished(place).any(|job| {
            matches!(&job.source, SourceView::Git { rev: brought, .. } if brought == rev)
                && job.order != order
                && job.origin != OriginView::Follow
                && deploys(job.action)
                && landed(&job.state)
        })
    }

    /// whether nothing was deployed from `git_ref` after `order`
    pub fn is_newest(&self, git_ref: &str, order: u64) -> bool {
        let newest = self
            .index
            .deployed
            .get(git_ref)
            .and_then(|orders| orders.first());
        newest.is_some_and(|(_, newest)| *newest == order)
    }

    /// the job of the last order before `order` that brought a machine to
    /// `git_ref`; one that failed everywhere brought nothing anywhere
    pub fn before(&self, git_ref: &str, order: u64) -> Option<&Arc<JobCard>> {
        let orders = self.index.deployed.get(git_ref)?;
        let at = orders.iter().position(|(_, known)| *known == order)?;
        orders[at + 1..].iter().find_map(|(_, earlier)| {
            self.ordered(*earlier)
                .map(|(_, job)| job)
                .find(|job| landed(&job.state))
        })
    }

    /// whether commit `rev` is on a branch nothing was deployed from
    pub fn is_aside(&self, rev: &str) -> bool {
        self.index.aside.contains(rev)
    }

    /// sorts every job by its order again
    fn index(&mut self) {
        let mut orders: HashMap<u64, Vec<(Place, u64)>> = HashMap::new();
        let mut followed: Vec<(Place, &Arc<JobCard>, &str)> = Vec::new();
        let mut deployed_refs: BTreeSet<&str> = BTreeSet::new();
        let mut deployed_revs: BTreeSet<&str> = BTreeSet::new();
        let mut built: Vec<(&str, &str)> = Vec::new();

        for (place, shelf) in self.shelves.iter().enumerate() {
            for job in shelf.finished.values().chain(shelf.live.values()) {
                let source = match &job.source {
                    SourceView::Git { rev, git_ref } => Some((rev.as_str(), git_ref.as_deref())),
                    _ => None,
                };
                if let Some((rev, Some(git_ref))) = source {
                    match deploys(job.action) {
                        true => {
                            deployed_refs.insert(git_ref);
                            deployed_revs.insert(rev);
                        }
                        false => built.push((rev, git_ref)),
                    }
                }
                if job.origin == OriginView::Follow {
                    if let Some((rev, Some(_))) = source {
                        followed.push((place, job, rev));
                    }
                    continue;
                }

                let Ok(id) = u64::from_str_radix(&job.order, 16) else {
                    continue;
                };
                newest_of(orders.entry(id).or_default(), place, job.id);
            }
        }

        let aside = built
            .into_iter()
            .filter(|(rev, git_ref)| {
                !deployed_refs.contains(git_ref) && !deployed_revs.contains(rev)
            })
            .map(|(rev, _)| rev.to_owned())
            .collect();
        let mut newest: Vec<(Timestamp, u64)> = orders
            .iter()
            .filter_map(|(id, jobs)| {
                let jobs = jobs
                    .iter()
                    .filter_map(|(place, job)| self.job(*place, *job));
                Some((jobs.map(|job| job.ordered_at).min()?, *id))
            })
            .collect();
        newest.sort_unstable_by(|one, other| other.cmp(one));

        let mut deployed: BTreeMap<String, Vec<(Timestamp, u64)>> = BTreeMap::new();
        let mut placed: HashMap<String, Vec<(Timestamp, u64)>> = HashMap::new();
        for (at, id) in &newest {
            let (place, job) = orders[id][0];
            let Some(job) = self.job(place, job).filter(|job| deploys(job.action)) else {
                continue;
            };
            let SourceView::Git { rev, git_ref } = &job.source else {
                continue;
            };
            entry(&mut placed, rev).push((*at, *id));
            if let Some(git_ref) = git_ref {
                match deployed.get_mut(git_ref) {
                    Some(orders) => orders.push((*at, *id)),
                    None => _ = deployed.insert(git_ref.clone(), vec![(*at, *id)]),
                }
            }
        }

        let mut caught_up: HashMap<u64, Vec<(Place, u64)>> = HashMap::new();
        for (place, job, rev) in followed {
            let orders = placed.get(rev).map_or(&[][..], Vec::as_slice);
            let mut before = orders.iter().filter(|(at, _)| *at <= job.ordered_at);
            // clocks differ, so one that seems to come first followed the first
            if let Some((_, order)) = before.next().or(orders.last()) {
                newest_of(caught_up.entry(*order).or_default(), place, job.id);
            }
        }
        self.index = Arc::new(Index {
            orders,
            newest,
            deployed,
            placed,
            caught_up,
            aside,
        });
    }
}

impl Shelf {
    /// whether `recent`, the newest finished jobs, leave out some the shelf
    /// does not hold. fewer than a view can hold are all there ever were
    fn look_for_gap(&mut self, recent: &[JobCard]) {
        let other = recent.iter().any(|job| {
            let known = self.finished.get(&job.id);
            known.is_some_and(|known| known.order != job.order)
        });
        let newest = recent.iter().map(|job| job.id).max().unwrap_or(0);
        let known = self.finished.last_key_value().map(|(id, _)| *id);
        if other || known.is_some_and(|known| newest < known && !recent.is_empty()) {
            // the machine was set up again and counts its jobs from one
            *self = Self::default();
        }

        let Some(oldest) = recent
            .last()
            .filter(|_| recent.len() >= MachineView::RECENT)
        else {
            return;
        };
        if self.finished.contains_key(&oldest.id) {
            return;
        }
        let unseen = match self.finished.last_key_value() {
            Some((known, _)) => newest.saturating_sub(*known),
            None => u64::from(Past::DEPTH),
        };
        let unseen = u32::try_from(unseen).unwrap_or(u32::MAX).min(Past::DEPTH);
        self.missing = Some(self.missing.unwrap_or(0).max(unseen));
    }

    /// adds the finished jobs among `jobs`, and says whether any was unknown.
    /// a finished job never changes, so one that is known stays as it is,
    /// with what its log told
    fn keep(&mut self, jobs: Vec<JobCard>) -> bool {
        let mut news = false;
        for job in jobs {
            let finished = matches!(job.state, JobStateView::Finished { .. });
            if finished && !self.finished.contains_key(&job.id) {
                self.finished.insert(job.id, Arc::new(job));
                news = true;
            }
        }
        news
    }
}

/// adds a machine's job, in place of an older one of the same machine.
/// machines come in inventory order, so only the last can be the same
fn newest_of(jobs: &mut Vec<(Place, u64)>, place: Place, id: u64) {
    match jobs.last_mut() {
        Some((last, known)) if *last == place => *known = id.max(*known),
        _ => jobs.push((place, id)),
    }
}

/// the value at `key`, which is copied only when it is new
fn entry<'a, T: Default>(map: &'a mut HashMap<String, T>, key: &str) -> &'a mut T {
    if !map.contains_key(key) {
        map.insert(key.to_owned(), T::default());
    }
    map.get_mut(key).expect("just inserted")
}

/// whether an action is meant to change the machine; a build only previews
pub fn deploys(action: ActionView) -> bool {
    action != ActionView::Build
}

/// whether the machine ended up with what was ordered
fn landed(state: &JobStateView) -> bool {
    matches!(
        state,
        JobStateView::Finished {
            outcome: OutcomeView::Succeeded | OutcomeView::UpToDate
        }
    )
}

/// the commits known, newest first, found by their hash
#[derive(Clone, Debug, Default)]
pub struct Commits {
    list: Vec<CommitView>,
    places: HashMap<String, usize>,
}

impl Commits {
    pub fn new(list: Vec<CommitView>) -> Self {
        let places = list
            .iter()
            .enumerate()
            .map(|(place, commit)| (commit.rev.clone(), place))
            .collect();
        Self { list, places }
    }

    pub fn list(&self) -> &[CommitView] {
        &self.list
    }

    /// the commits `newer` has on top of `older`, newest first; none when it
    /// is the older of the two, and unset unless both are known
    pub fn between(&self, older: &str, newer: &str) -> Option<&[CommitView]> {
        let (from, to) = (*self.places.get(newer)?, *self.places.get(older)?);
        Some(&self.list[from.min(to)..to])
    }

    /// the commits among `revs`, newest first
    pub fn named<'a>(&self, revs: impl Iterator<Item = &'a str>) -> Vec<CommitView> {
        let places: BTreeSet<usize> = revs
            .filter_map(|rev| self.places.get(rev).copied())
            .collect();
        places
            .into_iter()
            .map(|place| self.list[place].clone())
            .collect()
    }
}
