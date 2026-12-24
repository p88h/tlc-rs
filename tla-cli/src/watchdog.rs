//! O relógio de fundo dos limites de execução (card CD-TLARS-019): uma thread que levanta a bandeira de parada quando o tempo acaba ou a memória passa do limite, e que encerra o processo à força se a parada limpa não acontece dentro da tolerância.
//!
//! A parada limpa é cooperativa: a busca, os estados iniciais e a entrada do avaliador olham a bandeira. Um laço que não volta a nenhum desses pontos (uma enumeração enorme dentro de um operador, por exemplo) nunca a veria; por isso, depois de `TOLERANCE` desde a bandeira, a parada rígida escreve a mensagem do limite (sem os totais, que só a busca sabe) e sai com o código 4.

use std::io::Write;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tla_msg::limits::{Hit, Kind, LimitState, Settings};

use crate::refusal::EXIT_LIMIT;

/// Quanto o programa espera, depois de levantada a bandeira, pela parada limpa.
pub const TOLERANCE: Duration = Duration::from_secs(3);
/// De quanto em quanto tempo o relógio confere os limites (e a bandeira).
const TICK: Duration = Duration::from_millis(50);
/// Quanto a parada rígida espera a mensagem sair antes de encerrar o processo.
const HARD_WRITE_WAIT: Duration = Duration::from_millis(500);

/// O que se faz antes da parada rígida (o histórico de execuções fecha a execução aqui).
pub type BeforeExit = Box<dyn Fn(&Hit) + Send>;

/// O que o relógio precisa saber e fazer; os testes trocam a medida de memória e a parada rígida.
pub struct Config {
    pub settings: Settings,
    pub started: Instant,
    pub tolerance: Duration,
    /// Os bytes de memória em uso agora.
    pub memory: Box<dyn Fn() -> u64 + Send>,
    pub hard_stop: Box<dyn Fn(Hit) + Send>,
    pub before_exit: Option<BeforeExit>,
    pub live: Option<crate::live::LiveTracker>,
}

impl Config {
    pub fn program(
        settings: Settings,
        started: Instant,
        before_exit: Option<BeforeExit>,
        live: Option<crate::live::LiveTracker>,
    ) -> Config {
        Config {
            settings,
            started,
            tolerance: TOLERANCE,
            memory: Box::new(crate::allocator::live_bytes),
            hard_stop: Box::new(exit_hard),
            before_exit,
            live,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Running,
    /// O programa terminou sozinho: o relógio sai.
    Finished,
    /// A parada rígida começou: ninguém mais a interrompe.
    HardStopping,
}

struct Shared {
    phase: Mutex<Phase>,
    wake: Condvar,
}

/// O relógio em andamento.
pub struct Watchdog {
    shared: Arc<Shared>,
    handle: JoinHandle<()>,
}

/// Liga o relógio se algum limite foi pedido; sem limite não existe thread.
pub fn start(state: &'static LimitState, config: Config) -> Option<Watchdog> {
    if !config.settings.any() && config.live.is_none() {
        return None;
    }
    let shared = Arc::new(Shared {
        phase: Mutex::new(Phase::Running),
        wake: Condvar::new(),
    });
    let watched = Arc::clone(&shared);
    let handle = std::thread::Builder::new()
        .name("tlc-rs-limits".to_string())
        .spawn(move || watch(&watched, state, config))
        .expect("criar a thread do relógio dos limites");
    Some(Watchdog { shared, handle })
}

impl Watchdog {
    /// O programa terminou: o relógio sai. Se a parada rígida já começou, espera por ela (que
    /// encerra o processo).
    pub fn finish(self) {
        {
            let mut phase = self.shared.phase.lock().expect("fase do relógio");
            if *phase == Phase::Running {
                *phase = Phase::Finished;
            }
        }
        self.shared.wake.notify_all();
        self.handle.join().expect("a thread do relógio dos limites");
    }
}

fn watch(shared: &Shared, state: &'static LimitState, mut config: Config) {
    let mut flagged_at: Option<Instant> = None;
    loop {
        let cur_ram = (config.memory)();
        tla_msg::telemetry::state().record_ram(cur_ram);
        if let Some(live) = config.live.as_mut() {
            live.tick(state, config.started, cur_ram);
        }
        check_limits(state, &config);
        let in_checkpoint =
            tla_msg::telemetry::state().snapshot().stage == tla_msg::telemetry::Stage::Checkpoint;
        if in_checkpoint {
            flagged_at = None;
        } else if state.stopped() && flagged_at.is_none() {
            flagged_at = Some(Instant::now());
        }
        let mut wait = TICK;
        if let Some(at) = flagged_at {
            let left = config.tolerance.saturating_sub(at.elapsed());
            if left.is_zero() {
                hard_stop(shared, state, &config);
                let finished = *shared.phase.lock().expect("fase do relógio") == Phase::Finished;
                if finished {
                    if let Some(live) = config.live.as_mut() {
                        live.finish(config.started, (config.memory)());
                    }
                }
                return;
            }
            wait = wait.min(left);
        }
        let phase = shared.phase.lock().expect("fase do relógio");
        if *phase != Phase::Running {
            let cur_phase = *phase;
            drop(phase);
            if cur_phase == Phase::Finished {
                if let Some(live) = config.live.as_mut() {
                    live.finish(config.started, (config.memory)());
                }
            }
            return;
        }
        let (phase, _) = shared
            .wake
            .wait_timeout(phase, wait)
            .expect("espera do relógio");
        if *phase != Phase::Running {
            let cur_phase = *phase;
            drop(phase);
            if cur_phase == Phase::Finished {
                if let Some(live) = config.live.as_mut() {
                    live.finish(config.started, (config.memory)());
                }
            }
            return;
        }
    }
}

/// Confere o tempo e a memória; o primeiro limite atingido fica como a razão da parada.
fn check_limits(state: &LimitState, config: &Config) {
    if let Some(max) = config.settings.time_seconds {
        let elapsed = config.started.elapsed();
        if elapsed >= Duration::from_secs(max) {
            state.trip(Kind::Time, max, elapsed.as_secs());
        }
    }
    if let Some(max) = config.settings.memory_bytes {
        let used = (config.memory)();
        if used >= max {
            state.trip(Kind::Memory, max, used);
        }
    }
}

/// A tolerância acabou: se o programa ainda não terminou, a parada rígida.
fn hard_stop(shared: &Shared, state: &LimitState, config: &Config) {
    {
        let mut phase = shared.phase.lock().expect("fase do relógio");
        if *phase != Phase::Running {
            return;
        }
        *phase = Phase::HardStopping;
    }
    let hit = state
        .hit()
        .expect("a bandeira de parada subiu sem uma razão");
    if let Some(before_exit) = &config.before_exit {
        before_exit(&hit);
    }
    (config.hard_stop)(hit);
}

/// As linhas da parada rígida: a mensagem do limite e a nota de que os totais não existem.
pub fn hard_stop_lines(hit: &Hit) -> Vec<String> {
    let mut lines = vec![
        hit.message(),
        format!(
            "The search did not stop by itself within {} seconds: stopped without totals.",
            TOLERANCE.as_secs()
        ),
    ];
    if let Some(place) = tla_msg::slow::stuck() {
        lines.push(format!("Stopped inside: {place}."));
    }
    lines
}

/// O texto da parada rígida, com o fim de linha de cada linha.
fn hard_stop_text(hit: &Hit) -> String {
    hard_stop_lines(hit)
        .iter()
        .map(|line| format!("{line}\n"))
        .collect()
}

/// A parada rígida do programa: escreve o texto e sai com o código 4, sem passar pelo retorno da
/// busca. A escrita vai numa thread à parte e não se espera por ela além de `HARD_WRITE_WAIT`: se
/// quem lê a saída parou de ler, a thread da busca está presa na escrita com o bloqueio da saída, e
/// esperar por ele impediria a parada que existe justamente para esse caso.
fn exit_hard(hit: Hit) {
    let text = hard_stop_text(&hit);
    let (written, wait) = mpsc::channel();
    std::thread::spawn(move || {
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(text.as_bytes());
        let _ = out.flush();
        let _ = written.send(());
    });
    let _ = wait.recv_timeout(HARD_WRITE_WAIT);
    std::process::exit(EXIT_LIMIT);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaked(settings: Settings) -> &'static LimitState {
        let state = Box::leak(Box::new(LimitState::new()));
        state.configure(settings);
        state
    }

    fn config(settings: Settings, started: Instant, memory: u64) -> (Config, mpsc::Receiver<Hit>) {
        let (sender, receiver) = mpsc::channel();
        let sender = Mutex::new(sender);
        let config = Config {
            settings,
            started,
            tolerance: Duration::from_millis(150),
            memory: Box::new(move || memory),
            hard_stop: Box::new(move |hit| {
                sender.lock().unwrap().send(hit).unwrap();
            }),
            before_exit: None,
            live: None,
        };
        (config, receiver)
    }

    #[test]
    fn without_limits_there_is_no_clock() {
        let state = leaked(Settings::default());
        let (config, _) = config(Settings::default(), Instant::now(), 0);
        assert!(start(state, config).is_none());
    }

    #[test]
    fn the_time_limit_raises_the_flag_at_the_deadline_and_a_clean_end_cancels_the_hard_stop() {
        let settings = Settings {
            time_seconds: Some(2),
            ..Settings::default()
        };
        let state = leaked(settings);
        // O programa começou há 2 segundos: o prazo já venceu.
        let started = Instant::now() - Duration::from_secs(2);
        let (config, hard) = config(settings, started, 0);
        let watchdog = start(state, config).expect("relógio ligado");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !state.stopped() {
            assert!(Instant::now() < deadline, "a bandeira não subiu");
            std::thread::sleep(Duration::from_millis(5));
        }
        let hit = state.hit().expect("razão");
        assert_eq!((hit.kind, hit.limit), (Kind::Time, 2));
        assert!(hit.observed >= 2);
        // A parada limpa chega dentro da tolerância: o relógio sai sem a parada rígida.
        watchdog.finish();
        assert!(hard.try_recv().is_err(), "não houve parada rígida");
    }

    #[test]
    fn memory_over_the_limit_raises_the_flag() {
        let settings = Settings {
            memory_bytes: Some(1000),
            ..Settings::default()
        };
        let state = leaked(settings);
        let (config, _) = config(settings, Instant::now(), 5000);
        let watchdog = start(state, config).expect("relógio ligado");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !state.stopped() {
            assert!(Instant::now() < deadline, "a bandeira não subiu");
            std::thread::sleep(Duration::from_millis(5));
        }
        watchdog.finish();
        let hit = state.hit().expect("razão");
        assert_eq!(
            (hit.kind, hit.limit, hit.observed),
            (Kind::Memory, 1000, 5000)
        );
    }

    #[test]
    fn a_flag_that_nobody_answers_ends_in_the_hard_stop_after_the_tolerance() {
        let settings = Settings {
            output_bytes: Some(10),
            ..Settings::default()
        };
        let state = leaked(settings);
        let (config, hard) = config(settings, Instant::now(), 0);
        let watchdog = start(state, config).expect("relógio ligado");
        let raised = Instant::now();
        assert!(
            state.admit_output(20),
            "a linha que cruza sai e levanta a bandeira"
        );
        let hit = hard
            .recv_timeout(Duration::from_secs(5))
            .expect("a parada rígida");
        assert_eq!(hit.kind, Kind::Output);
        assert!(
            raised.elapsed() >= Duration::from_millis(150),
            "esperou a tolerância"
        );
        watchdog.finish();
    }

    #[test]
    fn the_hard_stop_text_names_the_limit_and_says_there_are_no_totals() {
        let hit = Hit {
            kind: Kind::Time,
            limit: 2,
            observed: 2,
        };
        let text = hard_stop_text(&hit);
        assert!(text.starts_with(
            "Error: tlc-rs stopped: the time limit of 2 seconds was reached (2 seconds elapsed).\n"
        ));
        assert!(text.ends_with("stopped without totals.\n"));
        assert!(!text.contains("Model checking completed"));
    }

    #[test]
    fn the_first_limit_reached_is_the_reason_even_if_the_other_follows() {
        let settings = Settings {
            time_seconds: Some(1),
            memory_bytes: Some(10),
            ..Settings::default()
        };
        let state = leaked(settings);
        state.trip(Kind::Output, 5, 6);
        let started = Instant::now() - Duration::from_secs(9);
        let (config, _) = config(settings, started, 99);
        let watchdog = start(state, config).expect("relógio ligado");
        std::thread::sleep(Duration::from_millis(80));
        watchdog.finish();
        assert_eq!(state.hit().map(|hit| hit.kind), Some(Kind::Output));
    }
}
