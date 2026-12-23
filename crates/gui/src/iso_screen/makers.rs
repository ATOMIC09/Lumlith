//! The window's tile makers: the one that makes the view and, beside it under a height cut, one
//! that holds the regions of the uncut world for the ceiling.

use std::sync::mpsc::{Receiver, TryRecvError};

use map::TileKey;

use crate::iso_worker::{IsoOf, IsoWorker, Message, SwingAsk};

/// A request: what the tiles show, which, and whether quick pictures will do.
pub type Want = (IsoOf, Vec<TileKey>, bool);

/// One worker with what was said to it.
struct Maker {
    worker: IsoWorker,
    messages: Receiver<Message>,
    /// The steps taken over from it.
    steps: u64,
    /// The last request.
    sent: Option<Want>,
    /// It was told to stop drawing and loading.
    held: bool,
}

impl Maker {
    fn new((worker, messages): (IsoWorker, Receiver<Message>)) -> Maker {
        Maker {
            worker,
            messages,
            steps: 0,
            sent: None,
            held: false,
        }
    }

    fn want(&mut self, want: Want) {
        if self.sent.as_ref() != Some(&want) {
            let (of, tiles, quick) = want.clone();
            self.worker.want(of, tiles, quick, self.steps);
            self.sent = Some(want);
            self.held = false;
        }
    }
}

/// The tile makers, started when they are first needed.
#[derive(Default)]
pub struct Makers {
    main: Option<Maker>,
    spare: Option<Maker>,
    /// Workers told to end that may not have yet.
    ended: Vec<IsoWorker>,
}

impl Makers {
    /// Whether a second maker runs.
    pub fn spare(&self) -> bool {
        self.spare.is_some()
    }

    /// Asks the main maker for `main`, unless it is held, and the second for `spare`; `start`
    /// makes a worker. A
    /// maker is not started for no tiles.
    pub fn want(
        &mut self,
        main: Option<Want>,
        spare: Option<Want>,
        start: impl Fn() -> (IsoWorker, Receiver<Message>),
    ) {
        if let Some(main) = main {
            if self.main.is_none() && !main.1.is_empty() {
                self.main = Some(Maker::new(start()));
            }
            if let Some(maker) = &mut self.main {
                maker.want(main);
            }
        }
        let Some(spare) = spare else {
            return;
        };
        if self.spare.is_none() && !spare.1.is_empty() {
            let maker = Maker::new(start());
            maker.worker.make_spare();
            self.spare = Some(maker);
        }
        if let Some(maker) = &mut self.spare {
            maker.want(spare);
        }
    }

    /// Asks the main maker to swing to `want`; false when there is none.
    pub fn swing(&mut self, want: Want, ask: SwingAsk) -> bool {
        let Some(maker) = &mut self.main else {
            return false;
        };
        maker.worker.swing(want.0, want.1.clone(), maker.steps, ask);
        maker.sent = Some(want);
        maker.held = false;
        true
    }

    /// Lets the swing draw its next picture.
    pub fn next_picture(&self) {
        self.both().for_each(|m| m.worker.next_picture());
    }

    /// Holds the swing at a share of its way, or lets it go to its end.
    pub fn hold_swing(&self, hold: Option<f64>) {
        self.both().for_each(|m| m.worker.hold_swing(hold));
    }

    /// Ends the swing at its goal at once.
    pub fn end_swing(&mut self) {
        for maker in [&mut self.main, &mut self.spare].into_iter().flatten() {
            maker.worker.end_swing();
            // The next request is sent even if it is the last one again.
            maker.sent = None;
        }
    }

    fn both(&self) -> impl Iterator<Item = &Maker> {
        [&self.main, &self.spare].into_iter().flatten()
    }

    /// Makes the main maker, which has the regions of the uncut picture `of`, the second one; a
    /// new main one is started when it is wanted.
    pub fn set_aside(&mut self, of: IsoOf) {
        let uncut = self
            .main
            .as_ref()
            .and_then(|m| m.sent.as_ref())
            .is_some_and(|sent| sent.0.cut.is_none() && sent.0.dim() == of.dim());
        if uncut && self.spare.is_none() {
            self.spare = self.main.take();
            if let Some(maker) = &self.spare {
                maker.worker.make_spare();
            }
        }
    }

    /// Ends the second maker.
    pub fn drop_spare(&mut self) {
        self.ended.retain(|w| !w.ended());
        if let Some(maker) = self.spare.take() {
            maker.worker.stop();
            self.ended.push(maker.worker);
        }
    }

    /// Stops the main maker's drawing and loading, so that the second one has the machine. It
    /// also has to be told when it has no tiles to draw, as it may still be finishing regions.
    pub fn hold_main(&mut self, of: IsoOf) {
        if let Some(maker) = &mut self.main
            && !maker.held
        {
            maker.worker.hold(of, maker.steps);
            // The next request is sent even if it is the last one again.
            maker.sent = None;
            maker.held = true;
        }
    }

    /// Stops all drawing until something is asked again.
    pub fn rest(&mut self, of: IsoOf) {
        for maker in [&mut self.main, &mut self.spare].into_iter().flatten() {
            maker.worker.rest(of, maker.steps);
            maker.sent = None;
            maker.held = false;
        }
    }

    /// The messages that have arrived, and whether a maker ended without a word.
    pub fn take(&mut self) -> (Vec<Message>, bool) {
        let mut all = Vec::new();
        let mut ended = false;
        for maker in [&mut self.main, &mut self.spare].into_iter().flatten() {
            loop {
                match maker.messages.try_recv() {
                    Ok(message) => {
                        // The worker counts its steps the same way.
                        maker.steps += u64::from(matches!(message, Message::Step { .. }));
                        all.push(message);
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        ended = true;
                        break;
                    }
                }
            }
        }
        (all, ended)
    }

    /// Tells all to end; gives one worker that ends when all have.
    pub fn close(&mut self) -> Option<IsoWorker> {
        self.drop_spare();
        let main = self.main.take().map(|m| m.worker);
        let mut one = main.or_else(|| self.ended.pop())?;
        one.stop();
        for other in self.ended.drain(..) {
            one.carry(other);
        }
        Some(one)
    }
}
