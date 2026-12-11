//! 시스템 "지금 재생 중"(모든 재생 앱)을 먼저 쓴다. 못 쓰는 동안은 음악 앱과 Spotify 만 읽고,
//! 시스템 쪽을 때때로 다시 시도해 되는 순간 넘어간다(켤 때 한 번 실패했다고 계속 좁게 읽지 않게).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use sidedesk_core::MusicAction;
use sidedesk_domain::{Changed, Picture, Player, PortError, Track};

/// 시스템 쪽을 다시 시도하는 간격
const RETRY: Duration = Duration::from_secs(30);

type Find = Box<dyn Fn() -> Option<Box<dyn Player>> + Send + Sync>;

#[derive(Default)]
struct State {
    /// 마지막으로 시도한 때
    tried: Option<Instant>,
    /// 보는 기기가 있으면 알릴 곳
    changed: Option<Changed>,
}

pub struct ChoosePlayer {
    find: Find,
    system: OnceLock<Box<dyn Player>>,
    apps: Box<dyn Player>,
    state: Mutex<State>,
    stopped: AtomicBool,
    retry: Duration,
}

impl ChoosePlayer {
    /// `find` 는 시스템 쪽을 쓸 수 있으면 돌려준다. `apps` 는 그동안 쓸 것.
    pub fn new(
        find: impl Fn() -> Option<Box<dyn Player>> + Send + Sync + 'static,
        apps: Box<dyn Player>,
    ) -> Self {
        Self {
            find: Box::new(find),
            system: OnceLock::new(),
            apps,
            state: Mutex::default(),
            stopped: AtomicBool::new(false),
            retry: RETRY,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|l| l.into_inner())
    }

    /// 시스템 쪽. 아직 없으면 간격이 지났을 때 다시 찾아 본다.
    fn system(&self) -> Option<&dyn Player> {
        if let Some(found) = self.system.get() {
            return Some(found.as_ref());
        }
        let mut state = self.state();
        if self.stopped.load(Ordering::SeqCst)
            || state.tried.is_some_and(|at| at.elapsed() < self.retry)
        {
            return None;
        }
        state.tried = Some(Instant::now());
        let found = (self.find)()?;
        if self.stopped.load(Ordering::SeqCst) {
            found.stop();
            return None;
        }
        // 감시를 시스템 쪽으로 옮긴다.
        self.apps.watch(None);
        found.watch(state.changed.clone());
        let found = self.system.get_or_init(|| found);
        Some(found.as_ref())
    }
}

impl Player for ChoosePlayer {
    fn now(&self) -> Result<(Track, Option<Picture>), PortError> {
        match self.system() {
            Some(system) => system.now(),
            None => self.apps.now(),
        }
    }

    fn command(&self, action: MusicAction) -> Result<(), PortError> {
        match self.system() {
            Some(system) => system.command(action),
            None => self.apps.command(action),
        }
    }

    fn watch(&self, changed: Option<Changed>) {
        let mut state = self.state();
        state.changed = changed.clone();
        match self.system.get() {
            Some(system) => system.watch(changed),
            None => self.apps.watch(changed),
        }
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let _state = self.state();
        if let Some(system) = self.system.get() {
            system.stop();
        }
        self.apps.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sidedesk_core::MusicPlayer;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    /// 이름표를 단 곡을 내고, 감시 여부를 남기는 가짜
    struct Fake {
        name: &'static str,
        watching: Arc<AtomicBool>,
    }

    impl Fake {
        fn new(name: &'static str) -> (Self, Arc<AtomicBool>) {
            let watching = Arc::new(AtomicBool::new(false));
            (
                Self {
                    name,
                    watching: Arc::clone(&watching),
                },
                watching,
            )
        }
    }

    impl Player for Fake {
        fn now(&self) -> Result<(Track, Option<Picture>), PortError> {
            let mut track = Track::nothing();
            track.player = MusicPlayer::System;
            track.title = self.name.into();
            Ok((track, None))
        }
        fn command(&self, _: MusicAction) -> Result<(), PortError> {
            Ok(())
        }
        fn watch(&self, changed: Option<Changed>) {
            self.watching.store(changed.is_some(), Ordering::SeqCst);
        }
    }

    fn title(player: &ChoosePlayer) -> String {
        player.now().unwrap().0.title
    }

    #[test]
    fn falls_back_then_moves_to_the_system_when_it_works() {
        let tries = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&tries);
        let (system, system_watching) = Fake::new("시스템");
        let system = Mutex::new(Some(system));
        let (apps, apps_watching) = Fake::new("음악 앱");
        let mut player = ChoosePlayer::new(
            move || {
                // 처음 두 번은 실패, 세 번째에 됨
                if counted.fetch_add(1, Ordering::SeqCst) < 2 {
                    return None;
                }
                system
                    .lock()
                    .unwrap()
                    .take()
                    .map(|p| Box::new(p) as Box<dyn Player>)
            },
            Box::new(apps),
        );
        player.retry = Duration::ZERO;
        player.watch(Some(Arc::new(|| {})));
        assert!(apps_watching.load(Ordering::SeqCst));

        assert_eq!(title(&player), "음악 앱");
        assert_eq!(title(&player), "음악 앱");
        assert_eq!(title(&player), "시스템", "세 번째 시도에 넘어감");
        assert!(system_watching.load(Ordering::SeqCst), "감시도 옮김");
        assert!(!apps_watching.load(Ordering::SeqCst));

        assert_eq!(title(&player), "시스템");
        assert_eq!(
            tries.load(Ordering::SeqCst),
            3,
            "찾은 뒤로는 다시 찾지 않음"
        );
    }

    #[test]
    fn waits_between_tries() {
        let tries = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&tries);
        let (apps, _) = Fake::new("음악 앱");
        let player = ChoosePlayer::new(
            move || {
                counted.fetch_add(1, Ordering::SeqCst);
                None
            },
            Box::new(apps),
        );
        for _ in 0..5 {
            assert_eq!(title(&player), "음악 앱");
        }
        assert_eq!(tries.load(Ordering::SeqCst), 1, "간격 안에는 한 번만");
    }

    #[test]
    fn stopped_never_tries_again() {
        let (apps, _) = Fake::new("음악 앱");
        let mut player = ChoosePlayer::new(|| panic!("끈 뒤에 찾음"), Box::new(apps));
        player.retry = Duration::ZERO;
        player.stop();
        assert_eq!(title(&player), "음악 앱");
    }
}
