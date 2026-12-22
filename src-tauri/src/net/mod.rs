//! The connection monitor: once a second it pings the router and 1.1.1.1 (and every ten
//! seconds times a DNS lookup), keeping the last 15 minutes. From that the bar shows how the
//! line is doing (a card, the Network view, a footer chip when it's bad), and the throughput
//! meters read the interface the internet actually goes through. Settings › Network turns it
//! off.

pub mod dns;
pub mod ip;
pub mod metrics;
mod platform;
pub mod ports;
pub mod speed;

use std::collections::VecDeque;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use serde::Serialize;

use metrics::{Bucket, Grade, HopStats, Ping, Sample};

/// How much the monitor keeps, a sample a second.
pub const WINDOW: Duration = Duration::from_secs(15 * 60);
const TICK: Duration = Duration::from_secs(1);
const TIMEOUT: Duration = Duration::from_secs(1);
/// A lookup can fairly take longer than a ping.
const DNS_TIMEOUT: Duration = Duration::from_secs(3);
/// The route and DNS servers are read again this often, and DNS timed this often.
const REREAD: Duration = Duration::from_secs(10);
/// A tick after longer than this (the computer asleep) is a gap, not loss.
const GAP_AFTER: Duration = Duration::from_secs(3);
const INTERNET: Ipv4Addr = Ipv4Addr::new(1, 1, 1, 1);
const SECOND_OPINION: Ipv4Addr = Ipv4Addr::new(8, 8, 8, 8);
/// The chart: 180 stretches of five seconds.
const BUCKETS: usize = 180;
const BUCKET_SECONDS: f64 = 5.0;

static ENABLED: AtomicBool = AtomicBool::new(true);
/// The monitor's thread, woken when it's turned back on.
static THREAD: OnceLock<std::thread::Thread> = OnceLock::new();

struct Monitor {
    clock: Instant,
    samples: VecDeque<Sample>,
    route: platform::Route,
    dns: Option<Ipv4Addr>,
    alert: Option<Alert>,
    last_bad: Option<f64>,
}

fn monitor() -> &'static Mutex<Option<Monitor>> {
    static MONITOR: OnceLock<Mutex<Option<Monitor>>> = OnceLock::new();
    MONITOR.get_or_init(Default::default)
}

/// Makes the monitor match the saved setting (Settings › Network): watching, or not, which
/// forgets what it measured. Startup calls it, and so does Settings after saving.
pub fn apply(settings: &crate::state::Persisted) {
    let enabled = settings.watch_connection;
    ENABLED.store(enabled, Ordering::SeqCst);
    if !enabled
        && let Ok(mut guard) = monitor().lock()
        && let Some(state) = guard.as_mut()
    {
        state.samples.clear();
        state.alert = None;
    }
    if enabled && let Some(thread) = THREAD.get() {
        thread.unpark();
    }
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// The interface the internet goes through, as the throughput counters name it.
pub fn primary_interface() -> Option<String> {
    monitor().lock().ok()?.as_ref()?.route.interface.clone()
}

/// Marks the newest sample (a speed test ran).
pub fn mark(flag: u8) {
    if let Ok(mut guard) = monitor().lock()
        && let Some(sample) = guard.as_mut().and_then(|state| state.samples.back_mut())
    {
        sample.flags |= flag;
    }
}

pub fn start() {
    if let Ok(handle) = std::thread::Builder::new()
        .name("net-monitor".into())
        .spawn(run)
    {
        let _ = THREAD.set(handle.thread().clone());
    }
}

fn run() {
    let clock = Instant::now();
    if let Ok(mut guard) = monitor().lock() {
        *guard = Some(Monitor {
            clock,
            samples: VecDeque::new(),
            route: platform::Route::default(),
            dns: None,
            alert: None,
            last_bad: None,
        });
    }
    let (Some(mut router), Some(mut internet)) = (platform::Pinger::new(), platform::Pinger::new())
    else {
        log::warn!("network monitor: ICMP isn't available");
        return;
    };
    // The router is pinged on a thread of its own while this one pings the internet, and DNS
    // is timed on another (some routers take a second to resolve), its answer landing in
    // whichever tick follows. Both live as long as the monitor, fed one job at a time.
    let (router_jobs, router_answers) = worker("net-router", move |(tick, ip): (u64, Ipv4Addr)| {
        (tick, router.ping(ip, TIMEOUT))
    });
    let (dns_jobs, dns_answers) = worker("net-dns", |server: Ipv4Addr| {
        Ping::from(platform::dns_rtt(server, DNS_TIMEOUT))
    });
    let mut route_watch = platform::RouteWatch::new();
    let mut tick = 0u64;
    let mut route = platform::Route::default();
    let mut dns: Option<Ipv4Addr> = None;
    let mut reread: Option<Instant> = None;
    let mut last_tick: Option<Instant> = None;
    let mut probe = Probe::default();
    loop {
        if !enabled() {
            last_tick = None;
            // Parked until Settings turns it back on.
            while !enabled() {
                std::thread::park_timeout(Duration::from_secs(30));
            }
        }
        let started = Instant::now();
        tick += 1;
        let mut flags = 0u8;
        if last_tick.is_some_and(|last| last.elapsed() > GAP_AFTER) {
            flags |= metrics::GAP;
        }
        last_tick = Some(started);

        let read_now = reread.is_none_or(|at| at.elapsed() >= REREAD);
        if read_now {
            reread = Some(started);
            if route_watch.changed() {
                let next = platform::route();
                if next.gateway != route.gateway && route.online {
                    flags |= metrics::NET_CHANGE;
                    probe = Probe::default();
                    ip::forget_public();
                }
                route = next;
                dns = platform::dns_servers().into_iter().next();
                if let Ok(mut guard) = monitor().lock()
                    && let Some(state) = guard.as_mut()
                {
                    state.route = route.clone();
                    state.dns = dns;
                }
            }
        }

        let (stats_down, stats_up) = {
            let totals = crate::stats::totals();
            (totals.net_down, totals.net_up)
        };
        let mut sample = Sample {
            at: started.duration_since(clock).as_secs_f64(),
            router: Ping::Skipped,
            internet: Ping::Skipped,
            dns: Ping::Skipped,
            down: stats_down,
            up: stats_up,
            flags,
        };

        if !route.online {
            sample.flags |= metrics::OFFLINE;
        } else {
            if read_now && let Some(server) = dns {
                let _ = dns_jobs.send(server);
            }
            let asked_router = route
                .gateway
                .is_some_and(|ip| router_jobs.send((tick, ip)).is_ok());
            let Probed {
                router,
                internet: internet_ping,
                flags,
                forgive,
            } = probe.step(
                Instant::now(),
                || {
                    let router = outcome(asked_router.then(|| answer_for(&router_answers, tick)));
                    if let Some(ping) = dns_answers.try_iter().last() {
                        sample.dns = ping;
                    }
                    router
                },
                |ip| internet.ping(ip, TIMEOUT),
                |ip| platform::tcp_rtt(ip, TIMEOUT),
            );
            sample.router = router;
            sample.internet = internet_ping;
            sample.flags |= flags;
            if forgive > 0
                && let Ok(mut guard) = monitor().lock()
                && let Some(state) = guard.as_mut()
            {
                for earlier in state.samples.iter_mut().rev().take(forgive) {
                    if earlier.internet == Ping::Lost {
                        earlier.internet = Ping::Skipped;
                    }
                }
            }
        }

        if let Ok(mut guard) = monitor().lock()
            && let Some(state) = guard.as_mut()
        {
            state.samples.push_back(sample);
            let oldest = sample.at - WINDOW.as_secs_f64();
            while state.samples.front().is_some_and(|s| s.at < oldest) {
                state.samples.pop_front();
            }
            update_alert(state, sample.at);
        }

        if let Some(wait) = TICK.checked_sub(started.elapsed()) {
            std::thread::sleep(wait);
        }
    }
}

/// How the internet is probed: internet probes lost in a row, until when ICMP is swapped for
/// a TCP connect (some networks drop ICMP past the router), and until when 8.8.8.8 stands in
/// for 1.1.1.1. A new network starts afresh.
#[derive(Default)]
struct Probe {
    lost_in_a_row: u32,
    tcp_until: Option<Instant>,
    second_until: Option<Instant>,
}

/// One tick's probes: the hops, the sample's flags, and how many earlier internet losses
/// turned out not to be loss.
struct Probed {
    router: Ping,
    internet: Ping,
    flags: u8,
    forgive: usize,
}

impl Probe {
    /// Pings the internet with `icmp` or `tcp`, and while that's under way waits on `router`
    /// for the router's answer.
    fn step(
        &mut self,
        now: Instant,
        router: impl FnOnce() -> Ping,
        mut icmp: impl FnMut(Ipv4Addr) -> Option<f32>,
        mut tcp: impl FnMut(Ipv4Addr) -> Option<f32>,
    ) -> Probed {
        // While ICMP seems blocked past the router, a TCP connect times the internet
        // instead, with ICMP tried again once a minute.
        let retry_icmp = self.tcp_until.is_some_and(|until| now >= until);
        let use_tcp = self.tcp_until.is_some() && !retry_icmp;
        let target = if self.second_until.is_some_and(|until| now < until) {
            SECOND_OPINION
        } else {
            INTERNET
        };
        let mut ping = if use_tcp { tcp(target) } else { icmp(target) };
        let router = router();
        let mut flags = 0;
        let mut forgive = 0;
        if retry_icmp {
            if ping.is_some() {
                self.tcp_until = None;
            } else {
                // Still blocked: back to TCP for another minute, and this tick by TCP too.
                self.tcp_until = Some(now + Duration::from_secs(60));
                ping = tcp(target);
                flags |= metrics::FALLBACK;
            }
        } else if use_tcp {
            flags |= metrics::FALLBACK;
        }
        if ping.is_some() {
            self.lost_in_a_row = 0;
        } else if !use_tcp {
            self.lost_in_a_row += 1;
            // 1.1.1.1 alone may be the one not answering: ask 8.8.8.8, and if it answers,
            // ping it for five minutes and don't count 1.1.1.1's silence as loss.
            if self.lost_in_a_row == 3 && target == INTERNET {
                ping = icmp(SECOND_OPINION);
                if ping.is_some() {
                    self.second_until = Some(now + Duration::from_secs(300));
                    forgive = 2;
                    self.lost_in_a_row = 0;
                }
            }
            // Ten in a row while the router answers: if a TCP connect gets through, the
            // network drops ICMP past the router, which isn't loss.
            if self.lost_in_a_row >= 10
                && self.lost_in_a_row.is_multiple_of(10)
                && router.ms().is_some()
                && let Some(ms) = tcp(target)
            {
                ping = Some(ms);
                self.tcp_until = Some(now + Duration::from_secs(60));
                flags |= metrics::FALLBACK;
                forgive = self.lost_in_a_row as usize - 1;
                self.lost_in_a_row = 0;
            }
        }
        Probed {
            router,
            internet: ping.into(),
            flags,
            forgive,
        }
    }
}

/// What the footer shows when the line is in trouble.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Alert {
    /// Much slower than usual: the last five seconds' median.
    Slow {
        ms: f32,
    },
    /// Probes lost in a row just now.
    Drop,
    Offline,
}

/// Slow: five seconds with the median over twice the 15-minute baseline and over 80 ms.
/// Any drop or being offline counts at once. It clears after ten seconds of nothing wrong.
fn update_alert(state: &mut Monitor, now: f64) {
    let samples: Vec<Sample> = state.samples.iter().copied().collect();
    let recent: Vec<&Sample> = samples.iter().filter(|s| now - s.at < 5.0).collect();
    let offline = samples
        .last()
        .is_some_and(|s| s.flags & metrics::OFFLINE != 0);
    let dropping = samples
        .iter()
        .rev()
        .take(3)
        .filter(|s| s.internet == Ping::Lost)
        .count()
        == 3;
    let mut recent_times: Vec<f32> = recent.iter().filter_map(|s| s.internet.ms()).collect();
    recent_times.sort_by(f32::total_cmp);
    let baseline = metrics::hop(samples.iter().map(|s| s.internet)).median;
    let slow = match (metrics::percentile(&recent_times, 0.5), baseline) {
        (Some(now_ms), Some(base)) if recent.len() >= 5 && now_ms > base * 2.0 && now_ms > 80.0 => {
            Some(now_ms)
        }
        _ => None,
    };
    let bad = if offline {
        Some(Alert::Offline)
    } else if dropping {
        Some(Alert::Drop)
    } else {
        slow.map(|ms| Alert::Slow { ms })
    };
    match bad {
        Some(alert) => {
            state.alert = Some(alert);
            state.last_bad = Some(now);
        }
        None => {
            if state.last_bad.is_some_and(|at| now - at >= 10.0) {
                state.alert = None;
            }
        }
    }
}

/// The footer's chip, when there's trouble; read with each stats reading.
pub fn alert() -> Option<Alert> {
    if !enabled() {
        return None;
    }
    monitor().lock().ok()?.as_ref()?.alert
}

/// What the card shows: the grade, the numbers, a sentence, and a sparkline of 15 minutes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub watching: bool,
    pub measured: bool,
    pub grade: Grade,
    pub median: Option<f32>,
    pub jitter: Option<f32>,
    pub loss: f32,
    pub verdict: String,
    pub offline: bool,
    /// The internet's median for each of 180 five-second stretches, oldest first.
    pub spark: Vec<Option<f32>>,
    /// Which of those stretches lost probes.
    pub spark_lost: Vec<bool>,
    pub gateway: Option<String>,
    pub dns: Option<String>,
    /// The local network's name for sentences: "Wi-Fi" or "network".
    pub link: String,
    pub alert: Option<Alert>,
}

/// The Network view: the chart, the hops, the drops and the throughput.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub summary: Summary,
    pub buckets: Vec<Bucket>,
    pub router: HopStats,
    pub internet: HopStats,
    pub dns_hop: HopStats,
    /// Drops, by seconds ago and length.
    pub drops: Vec<DropAgo>,
    /// Bytes moved in the window, and the busiest second, each way.
    pub used_down: u64,
    pub used_up: u64,
    pub peak_down: u64,
    pub peak_up: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropAgo {
    pub ago: f64,
    pub seconds: u32,
    pub past_router: bool,
}

fn link_word(route: &platform::Route) -> String {
    match route.interface.as_deref().map(ip::describe) {
        Some((ip::Link::Wifi, _)) => "Wi-Fi".into(),
        _ => "network".into(),
    }
}

/// A copy of what the monitor holds, taken under the lock and worked on outside it.
struct Snapshot {
    samples: Vec<Sample>,
    now: f64,
    route: platform::Route,
    dns: Option<Ipv4Addr>,
    alert: Option<Alert>,
}

fn snapshot() -> Option<Snapshot> {
    let guard = monitor().lock().ok()?;
    let state = guard.as_ref()?;
    Some(Snapshot {
        samples: state.samples.iter().copied().collect(),
        now: state.clock.elapsed().as_secs_f64(),
        route: state.route.clone(),
        dns: state.dns,
        alert: state.alert,
    })
}

/// The card, from the snapshot and its internet hop and chart, worked out once by the caller.
fn summarize(snapshot: &Snapshot, internet: &HopStats, buckets: &[Bucket]) -> Summary {
    let Snapshot {
        samples,
        now,
        route,
        dns,
        alert,
    } = snapshot;
    let link = link_word(route);
    Summary {
        watching: enabled(),
        measured: internet.sent > 0,
        grade: metrics::grade(internet),
        median: internet.median,
        jitter: internet.jitter,
        loss: internet.loss,
        verdict: metrics::verdict(samples, internet, *now, &link),
        offline: samples
            .last()
            .is_some_and(|s| s.flags & metrics::OFFLINE != 0),
        spark: buckets.iter().map(|bucket| bucket.median).collect(),
        spark_lost: buckets.iter().map(|bucket| bucket.lost > 0).collect(),
        gateway: route.gateway.map(|ip| ip.to_string()),
        dns: dns.map(|ip| ip.to_string()),
        link,
        alert: if enabled() { *alert } else { None },
    }
}

fn internet_hop(samples: &[Sample]) -> HopStats {
    metrics::hop(samples.iter().map(|s| s.internet))
}

fn chart(samples: &[Sample], now: f64) -> Vec<Bucket> {
    metrics::buckets(samples, now, BUCKETS, BUCKET_SECONDS)
}

pub fn summary() -> Option<Summary> {
    let snapshot = snapshot()?;
    let internet = internet_hop(&snapshot.samples);
    let buckets = chart(&snapshot.samples, snapshot.now);
    Some(summarize(&snapshot, &internet, &buckets))
}

pub fn history() -> Option<History> {
    let snapshot = snapshot()?;
    let (samples, now) = (&snapshot.samples, snapshot.now);
    let drops = metrics::drops(samples)
        .into_iter()
        .map(|drop| DropAgo {
            ago: now - drop.start,
            seconds: drop.seconds,
            past_router: drop.past_router,
        })
        .collect();
    let internet = internet_hop(samples);
    let buckets = chart(samples, now);
    Some(History {
        summary: summarize(&snapshot, &internet, &buckets),
        buckets,
        router: metrics::hop(samples.iter().map(|s| s.router)),
        internet,
        dns_hop: metrics::hop(samples.iter().map(|s| s.dns)),
        drops,
        used_down: samples.iter().map(|s| s.down).sum(),
        used_up: samples.iter().map(|s| s.up).sum(),
        peak_down: samples.iter().map(|s| s.down).max().unwrap_or(0),
        peak_up: samples.iter().map(|s| s.up).max().unwrap_or(0),
    })
}

/// A ping to 1.1.1.1 on its own socket, for the speed test's loaded-latency readings.
pub fn ping_internet() -> Option<f32> {
    thread_local! {
        static PINGER: std::cell::RefCell<Option<platform::Pinger>> =
            std::cell::RefCell::new(platform::Pinger::new());
    }
    PINGER.with(|pinger| pinger.borrow_mut().as_mut()?.ping(INTERNET, TIMEOUT))
}

/// A thread that runs `job` on each input sent to it and sends back what it returns, until
/// either end hangs up.
fn worker<In, Out>(
    name: &str,
    mut job: impl FnMut(In) -> Out + Send + 'static,
) -> (mpsc::Sender<In>, mpsc::Receiver<Out>)
where
    In: Send + 'static,
    Out: Send + 'static,
{
    let (jobs, inbox) = mpsc::channel::<In>();
    let (outbox, answers) = mpsc::channel::<Out>();
    let spawned = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            for input in inbox {
                if outbox.send(job(input)).is_err() {
                    break;
                }
            }
        });
    if let Err(err) = spawned {
        log::warn!("network monitor: couldn't start {name}: {err}");
    }
    (jobs, answers)
}

/// The router's answer for `tick`, skipping any that came back too late for an earlier one.
/// None when it got no reply.
fn answer_for(answers: &mpsc::Receiver<(u64, Option<f32>)>, tick: u64) -> Option<f32> {
    let deadline = Instant::now() + TIMEOUT + Duration::from_millis(500);
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        match answers.recv_timeout(left) {
            Ok((answered, ms)) if answered == tick => return ms,
            Ok(_) => continue,
            Err(_) => return None,
        }
    }
}

fn outcome(ping: Option<Option<f32>>) -> Ping {
    ping.map_or(Ping::Skipped, Ping::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(at: f64, internet: Ping) -> Sample {
        Sample {
            at,
            router: Ping::Ms(2.0),
            internet,
            dns: Ping::Skipped,
            down: 0,
            up: 0,
            flags: 0,
        }
    }

    fn watching() -> Monitor {
        Monitor {
            clock: Instant::now(),
            samples: VecDeque::new(),
            route: platform::Route::default(),
            dns: None,
            alert: None,
            last_bad: None,
        }
    }

    /// Records `sample` the way the monitor's loop does, and says what the chip shows.
    fn tick(state: &mut Monitor, sample: Sample) -> Option<Alert> {
        state.samples.push_back(sample);
        update_alert(state, sample.at);
        state.alert
    }

    /// One tick of `probe` at `at` seconds, with ICMP and TCP answering as told; says what
    /// came of it and which probes went out.
    fn probe_at(
        probe: &mut Probe,
        start: Instant,
        at: u64,
        router: Ping,
        icmp: impl Fn(Ipv4Addr) -> Option<f32>,
        tcp: impl Fn(Ipv4Addr) -> Option<f32>,
    ) -> (Probed, Vec<String>) {
        let sent = std::cell::RefCell::new(Vec::new());
        let probed = probe.step(
            start + Duration::from_secs(at),
            || router,
            |ip| {
                sent.borrow_mut().push(format!("icmp {ip}"));
                icmp(ip)
            },
            |ip| {
                sent.borrow_mut().push(format!("tcp {ip}"));
                tcp(ip)
            },
        );
        (probed, sent.into_inner())
    }

    #[test]
    fn a_silent_1_1_1_1_hands_over_to_8_8_8_8_for_five_minutes() {
        let (mut probe, start) = (Probe::default(), Instant::now());
        let only_google = |ip: Ipv4Addr| (ip == SECOND_OPINION).then_some(15.0);
        let none = |_| None;
        for at in 0..2 {
            let (probed, sent) = probe_at(&mut probe, start, at, Ping::Ms(2.0), only_google, none);
            assert_eq!((probed.internet, probed.forgive), (Ping::Lost, 0));
            assert_eq!(sent, ["icmp 1.1.1.1"]);
        }
        let (probed, sent) = probe_at(&mut probe, start, 2, Ping::Ms(2.0), only_google, none);
        assert_eq!((probed.internet, probed.forgive), (Ping::Ms(15.0), 2));
        assert_eq!(sent, ["icmp 1.1.1.1", "icmp 8.8.8.8"]);
        let (_, sent) = probe_at(&mut probe, start, 301, Ping::Ms(2.0), only_google, none);
        assert_eq!(sent, ["icmp 8.8.8.8"]);
        let (_, sent) = probe_at(&mut probe, start, 302, Ping::Ms(2.0), only_google, none);
        assert_eq!(sent, ["icmp 1.1.1.1"]);
    }

    #[test]
    fn icmp_blocked_past_the_router_falls_back_to_tcp_for_a_minute() {
        let (mut probe, start) = (Probe::default(), Instant::now());
        let tcp = |_| Some(30.0);
        for at in 0..9 {
            let (probed, _) = probe_at(&mut probe, start, at, Ping::Ms(2.0), |_| None, tcp);
            assert_eq!(probed.internet, Ping::Lost);
        }
        let (probed, sent) = probe_at(&mut probe, start, 9, Ping::Ms(2.0), |_| None, tcp);
        assert_eq!(probed.internet, Ping::Ms(30.0));
        assert_eq!(probed.flags, metrics::FALLBACK);
        assert_eq!(probed.forgive, 9);
        assert_eq!(sent, ["icmp 1.1.1.1", "tcp 1.1.1.1"]);
        // The next minute goes by TCP.
        let (probed, sent) = probe_at(&mut probe, start, 68, Ping::Ms(2.0), |_| None, tcp);
        assert_eq!(
            (probed.internet, probed.flags),
            (Ping::Ms(30.0), metrics::FALLBACK)
        );
        assert_eq!(sent, ["tcp 1.1.1.1"]);
        // Then ICMP is tried again; still blocked, back to TCP for this tick and a minute more.
        let (probed, sent) = probe_at(&mut probe, start, 69, Ping::Ms(2.0), |_| None, tcp);
        assert_eq!(
            (probed.internet, probed.flags),
            (Ping::Ms(30.0), metrics::FALLBACK)
        );
        assert_eq!(sent, ["icmp 1.1.1.1", "tcp 1.1.1.1"]);
        let (_, sent) = probe_at(&mut probe, start, 128, Ping::Ms(2.0), |_| None, tcp);
        assert_eq!(sent, ["tcp 1.1.1.1"]);
        // ICMP answering again ends the fallback.
        let icmp = |_| Some(20.0);
        let (probed, sent) = probe_at(&mut probe, start, 129, Ping::Ms(2.0), icmp, tcp);
        assert_eq!((probed.internet, probed.flags), (Ping::Ms(20.0), 0));
        assert_eq!(sent, ["icmp 1.1.1.1"]);
        let (_, sent) = probe_at(&mut probe, start, 130, Ping::Ms(2.0), icmp, tcp);
        assert_eq!(sent, ["icmp 1.1.1.1"]);
    }

    #[test]
    fn losses_while_the_router_is_down_are_never_forgiven() {
        let (mut probe, start) = (Probe::default(), Instant::now());
        for at in 0..30 {
            let (probed, sent) =
                probe_at(&mut probe, start, at, Ping::Lost, |_| None, |_| Some(30.0));
            assert_eq!(
                (probed.internet, probed.flags, probed.forgive),
                (Ping::Lost, 0, 0)
            );
            assert!(sent.iter().all(|probe| probe.starts_with("icmp")));
        }
    }

    #[test]
    fn being_offline_outranks_a_drop() {
        let mut state = watching();
        for at in 0..3 {
            tick(&mut state, sample(f64::from(at), Ping::Lost));
        }
        assert_eq!(state.alert, Some(Alert::Drop));
        let mut offline = sample(3.0, Ping::Lost);
        offline.flags |= metrics::OFFLINE;
        assert_eq!(tick(&mut state, offline), Some(Alert::Offline));
    }

    #[test]
    fn three_lost_in_a_row_is_a_drop_and_a_forgiven_one_breaks_the_run() {
        let mut state = watching();
        tick(&mut state, sample(0.0, Ping::Lost));
        tick(&mut state, sample(1.0, Ping::Skipped));
        assert_eq!(tick(&mut state, sample(2.0, Ping::Lost)), None);
        assert_eq!(tick(&mut state, sample(3.0, Ping::Lost)), None);
        assert_eq!(tick(&mut state, sample(4.0, Ping::Lost)), Some(Alert::Drop));
    }

    #[test]
    fn slow_is_five_seconds_at_twice_the_usual_and_over_80_ms() {
        let mut state = watching();
        let mut at = 0.0;
        let mut run = |state: &mut Monitor, ms: f32, count: usize, every: f64| {
            let mut shown = None;
            for _ in 0..count {
                shown = tick(state, sample(at, Ping::Ms(ms)));
                at += every;
            }
            shown
        };
        assert_eq!(run(&mut state, 30.0, 60, 1.0), None);
        // More than twice a 30 ms baseline, but not slow enough to notice.
        assert_eq!(run(&mut state, 70.0, 5, 1.0), None);
        assert_eq!(run(&mut state, 30.0, 10, 1.0), None);
        // Fewer than five samples in five seconds can't say.
        assert_eq!(run(&mut state, 200.0, 10, 1.5), None);
        assert_eq!(run(&mut state, 30.0, 10, 1.0), None);
        // The median of the last five: two slow ones aren't it, three are.
        assert_eq!(run(&mut state, 200.0, 2, 1.0), None);
        assert_eq!(
            run(&mut state, 200.0, 1, 1.0),
            Some(Alert::Slow { ms: 200.0 })
        );
    }

    #[test]
    fn the_chip_clears_ten_seconds_after_the_last_bad_sample() {
        let mut state = watching();
        for at in 0..3 {
            tick(&mut state, sample(f64::from(at), Ping::Lost));
        }
        assert_eq!(state.alert, Some(Alert::Drop));
        assert_eq!(
            tick(&mut state, sample(3.0, Ping::Ms(20.0))),
            Some(Alert::Drop)
        );
        assert_eq!(
            tick(&mut state, sample(11.9, Ping::Ms(20.0))),
            Some(Alert::Drop)
        );
        assert_eq!(tick(&mut state, sample(12.0, Ping::Ms(20.0))), None);
    }

    /// Run by hand: `cargo test probes_this_network -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn probes_this_network() {
        let route = platform::route();
        println!("route {route:?}");
        let mut pinger = platform::Pinger::new().expect("ICMP");
        if let Some(gateway) = route.gateway {
            println!("router {:?}", pinger.ping(gateway, TIMEOUT));
        }
        println!("1.1.1.1 {:?}", pinger.ping(INTERNET, TIMEOUT));
        println!("tcp {:?}", platform::tcp_rtt(INTERNET, TIMEOUT));
        let servers = platform::dns_servers();
        println!("dns servers {servers:?}");
        if let Some(server) = servers.first() {
            println!("dns {:?}", platform::dns_rtt(*server, DNS_TIMEOUT));
        }
    }
}
