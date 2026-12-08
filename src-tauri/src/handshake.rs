//! The exchange between a window that shows one word at a time and its
//! page (the hover popup's, docs/spec-v2.md, "Popup", and the lookup
//! window's, `lookup.rs`). Pure, so it is
//! unit-tested on every platform; the window's module emits the events and
//! shows and hides the window as it says.
//!
//! - Each word sent gets the next sequence number. The page gets it at once
//!   if it listens, else the latest one is held for it until it says it
//!   does ([`Handshake::page_ready`]).
//! - The page renders the word, then asks for it to be presented: only the
//!   latest word is, once, so the window never shows on the last article.
//! - Hiding goes through the page too: a dismissal asks it to blank itself
//!   (or hides at once while it doesn't listen), and the page then asks for
//!   the window to hide. A hide for a word older than the latest is
//!   ignored.

/// What [`Handshake::send`] says to do with the word.
#[derive(Debug, PartialEq, Eq)]
pub enum Sent<P> {
    /// Emit it to the page, which listens.
    Emit(P),
    /// Nothing: it waits for [`Handshake::page_ready`].
    Held,
}

/// What [`Handshake::dismiss`] says to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Dismiss {
    /// Nothing: the word isn't the one shown.
    Ignored,
    /// Ask the page to blank itself and then hide word `seq`; hide the
    /// window at once if it can't be asked.
    AskPage(u64),
    /// Hide the window at once: the page doesn't listen.
    HideNow,
}

/// The handshake's state for one window: words of payload `P`, each with
/// what presenting it needs, `T`, and once presented, what is known of it
/// on screen, `S`.
#[derive(Debug)]
pub struct Handshake<P, T, S> {
    seq: u64,
    ready: bool,
    waiting: Option<P>,
    pending: Option<(u64, T)>,
    shown: Option<S>,
}

impl<P, T, S> Default for Handshake<P, T, S> {
    fn default() -> Self {
        Self { seq: 0, ready: false, waiting: None, pending: None, shown: None }
    }
}

impl<P, T, S> Handshake<P, T, S> {
    /// A new word: `make` builds its payload and what presenting it needs.
    pub fn send(&mut self, make: impl FnOnce(u64) -> (P, T)) -> Sent<P> {
        self.seq += 1;
        let (payload, pending) = make(self.seq);
        self.pending = Some((self.seq, pending));
        if self.ready {
            Sent::Emit(payload)
        } else {
            self.waiting = Some(payload);
            Sent::Held
        }
    }

    /// The page listens: returns the word held for it, if any.
    pub fn page_ready(&mut self) -> Option<P> {
        self.ready = true;
        self.waiting.take()
    }

    /// The page has rendered word `seq`: what presenting it needs, unless
    /// a newer word came since or it was presented or hidden already. The
    /// caller then shows it and says so with [`Handshake::showing`].
    pub fn present(&mut self, seq: u64) -> Option<T> {
        // Only the latest word is pending: each word sent replaces it.
        self.pending.take_if(|(pending, _)| *pending == seq).map(|(_, pending)| pending)
    }

    /// The word just presented is on screen, as `shown`.
    pub fn showing(&mut self, shown: S) {
        self.shown = Some(shown);
    }

    /// The word on screen, if any.
    pub fn shown(&self) -> Option<&S> {
        self.shown.as_ref()
    }

    /// The word on screen, to keep what is known of it current.
    pub fn shown_mut(&mut self) -> Option<&mut S> {
        self.shown.as_mut()
    }

    /// The page has blanked itself to hide word `seq`: whether to hide the
    /// window, as it does unless a newer word came since.
    pub fn hide(&mut self, seq: u64) -> bool {
        if seq != self.seq {
            return false;
        }
        self.shown = None;
        self.pending = None;
        true
    }

    /// Word `seq` is to hide (a dismissal rule fired): no longer shown from
    /// now on, and on screen once the page has blanked itself.
    pub fn dismiss(&mut self, seq: u64) -> Dismiss {
        if seq != self.seq || self.shown.take().is_none() {
            return Dismiss::Ignored;
        }
        if self.ready { Dismiss::AskPage(seq) } else { Dismiss::HideNow }
    }

    /// The window's × (or the system) asks it to close: dismisses the
    /// latest word.
    pub fn close(&mut self) -> Dismiss {
        self.dismiss(self.seq)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_sent_before_the_page_is_ready_is_held_until_it_is() {
        let mut page: Handshake<&str, (), ()> = Handshake::default();
        assert_eq!(page.send(|_| ("fox", ())), Sent::Held);
        assert_eq!(page.page_ready(), Some("fox"));
        assert_eq!(page.page_ready(), None, "delivered once");
    }

    /// A handshake whose page listens.
    fn ready() -> Handshake<u64, &'static str, &'static str> {
        let mut page = Handshake::default();
        page.page_ready();
        page
    }

    #[test]
    fn only_the_latest_word_is_presented_and_only_once() {
        let mut page = ready();
        assert_eq!(page.send(|seq| (seq, "first place")), Sent::Emit(1));
        assert_eq!(page.send(|seq| (seq, "second place")), Sent::Emit(2));
        assert_eq!(page.present(1), None, "outdated");
        assert_eq!(page.present(2), Some("second place"));
        assert_eq!(page.present(2), None, "once");
    }

    /// A handshake showing word 2, its first word outdated.
    fn showing_second() -> Handshake<u64, &'static str, &'static str> {
        let mut page = ready();
        page.send(|seq| (seq, "first place"));
        page.send(|seq| (seq, "second place"));
        let place = page.present(2).expect("latest");
        page.showing(place);
        page
    }

    #[test]
    fn an_outdated_hide_is_ignored_and_the_latest_one_hides() {
        let mut page = showing_second();
        assert!(!page.hide(1));
        assert_eq!(page.shown(), Some(&"second place"));
        assert!(page.hide(2));
        assert_eq!(page.shown(), None);
    }

    #[test]
    fn a_hide_before_the_word_is_presented_drops_it() {
        let mut page = ready();
        page.send(|seq| (seq, "place"));
        assert!(page.hide(1));
        assert_eq!(page.present(1), None);
    }

    #[test]
    fn a_dismissal_asks_the_page_to_hide_the_word_shown() {
        let mut page = showing_second();
        assert_eq!(page.dismiss(1), Dismiss::Ignored, "outdated");
        assert_eq!(page.dismiss(2), Dismiss::AskPage(2));
        assert_eq!(page.shown(), None, "no longer shown as far as the worker goes");
        assert_eq!(page.dismiss(2), Dismiss::Ignored, "once");
    }

    #[test]
    fn nothing_shown_is_not_dismissed() {
        let mut page = ready();
        page.send(|seq| (seq, "place"));
        assert_eq!(page.dismiss(1), Dismiss::Ignored);
        assert_eq!(page.close(), Dismiss::Ignored);
    }

    #[test]
    fn closing_while_the_page_isnt_listening_hides_the_window_at_once() {
        // Shown, though its page never said it listens.
        let mut page: Handshake<u64, (), ()> = Handshake::default();
        page.send(|seq| (seq, ()));
        page.present(1).expect("latest");
        page.showing(());
        assert_eq!(page.close(), Dismiss::HideNow);
        assert_eq!(page.shown(), None);
    }

    #[test]
    fn closing_asks_the_listening_page_to_hide_the_latest_word() {
        let mut page = showing_second();
        assert_eq!(page.close(), Dismiss::AskPage(2));
    }
}
