// A big folder is sent in chunks, so the views paint its first rows while the rest are still read, and a stale listing can stop.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::domain::error::R;

// The first chunk is small so the view paints at once; later ones are larger so a huge folder is not thousands of messages.
pub const FIRST_CHUNK: usize = 100;
pub const CHUNK: usize = 500;

static LISTINGS: Mutex<Option<HashMap<u32, Arc<AtomicBool>>>> = Mutex::new(None);

fn with_listings<T>(f: impl FnOnce(&mut HashMap<u32, Arc<AtomicBool>>) -> T) -> T {
    f(LISTINGS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

// Registered for as long as one listing runs, so the window can stop it by its request id.
pub struct Ticket {
    request: u32,
    flag: Arc<AtomicBool>,
}

impl Ticket {
    pub fn take(request: u32) -> Ticket {
        let flag = Arc::new(AtomicBool::new(false));
        with_listings(|all| all.insert(request, flag.clone()));
        Ticket { request, flag }
    }

    pub fn cancelled(&self) -> bool {
        self.flag.load(Ordering::Relaxed)
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        with_listings(|all| {
            // A later listing may have reused the id; only this one's own entry goes.
            if all.get(&self.request).is_some_and(|f| Arc::ptr_eq(f, &self.flag)) {
                all.remove(&self.request);
            }
        });
    }
}

// Only a listing still running is marked, so a late cancel can never stop a later one; the window ignores stale rows anyway.
pub fn cancel(request: u32) {
    with_listings(|all| {
        if let Some(flag) = all.get(&request) {
            flag.store(true, Ordering::Relaxed);
        }
    });
}

// Builds each item and sends the rows in chunks; false when the listing was cancelled before its end.
pub fn in_chunks<T, U>(items: impl IntoIterator<Item = T>, cancelled: impl Fn() -> bool, mut build: impl FnMut(T) -> R<U>, mut send: impl FnMut(Vec<U>) -> R<()>) -> R<bool> {
    let mut size = FIRST_CHUNK;
    let mut chunk = Vec::with_capacity(size);
    for item in items {
        if cancelled() {
            return Ok(false);
        }
        chunk.push(build(item)?);
        if chunk.len() == size {
            send(std::mem::take(&mut chunk))?;
            size = CHUNK;
        }
    }
    if !chunk.is_empty() {
        send(chunk)?;
    }
    Ok(!cancelled())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn sizes(count: usize) -> Vec<usize> {
        let mut sent = Vec::new();
        assert!(in_chunks(0..count, || false, Ok, |c| Ok(sent.push(c.len()))).unwrap());
        sent
    }

    #[test]
    fn a_small_folder_goes_in_one_chunk_and_an_empty_one_sends_nothing() {
        assert_eq!(sizes(0), Vec::<usize>::new());
        assert_eq!(sizes(40), [40]);
        assert_eq!(sizes(FIRST_CHUNK), [FIRST_CHUNK]);
    }

    #[test]
    fn the_first_chunk_is_small_and_the_rest_are_large_in_order() {
        assert_eq!(sizes(FIRST_CHUNK + CHUNK * 2 + 7), [FIRST_CHUNK, CHUNK, CHUNK, 7]);
        let mut all = Vec::new();
        in_chunks(0..1234, || false, |i| Ok(i * 2), |c| Ok(all.extend(c))).unwrap();
        assert_eq!(all, (0..1234).map(|i| i * 2).collect::<Vec<_>>());
    }

    #[test]
    fn a_cancel_stops_building_and_sending() {
        let built = Cell::new(0);
        let mut sent = 0;
        let done = in_chunks(0..10_000, || built.get() >= FIRST_CHUNK + 10, |i| Ok(built.set(built.get() + 1)).map(|_| i), |c| Ok(sent += c.len())).unwrap();
        assert!(!done);
        assert_eq!((built.get(), sent), (FIRST_CHUNK + 10, FIRST_CHUNK));
    }

    #[test]
    fn a_build_error_ends_the_listing() {
        let mut sent = 0;
        let failed = in_chunks(0..300, || false, |i| if i == 150 { Err(crate::domain::error::FmError::Internal { message: "x".into() }) } else { Ok(i) }, |c| Ok(sent += c.len()));
        assert!(failed.is_err());
        assert_eq!(sent, FIRST_CHUNK);
    }

    #[test]
    fn cancel_marks_only_the_running_ticket_and_a_finished_one_leaves_no_trace() {
        let ticket = Ticket::take(910_001);
        let other = Ticket::take(910_002);
        cancel(910_001);
        assert!(ticket.cancelled() && !other.cancelled());
        drop(ticket);
        cancel(910_001);
        assert!(!Ticket::take(910_001).cancelled());
        assert!(with_listings(|all| !all.contains_key(&910_001)));
    }

    #[test]
    fn a_reused_id_keeps_the_newer_listing_when_the_older_ends() {
        let old = Ticket::take(910_003);
        let new = Ticket::take(910_003);
        drop(old);
        cancel(910_003);
        assert!(new.cancelled());
    }
}
