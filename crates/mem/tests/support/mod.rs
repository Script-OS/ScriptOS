#![allow(dead_code)]
use mem::{Heap, Owner, Page, PAGE};

pub const OWNER: Owner = Owner {
    thread: 1,
    epoch: 7,
};
pub const REMOTE: Owner = Owner {
    thread: 2,
    epoch: 3,
};

pub fn with_heap(count: usize, run: impl FnOnce(&mut Heap<'_>, *mut u8)) {
    let mut arena = vec![0u8; count * PAGE + PAGE - 1];
    let padding = (PAGE - arena.as_ptr() as usize % PAGE) % PAGE;
    let base = unsafe { arena.as_mut_ptr().add(padding) };
    let mut pages: Vec<Page> = (0..count).map(|_| Page::EMPTY).collect();
    let mut heap = unsafe { Heap::new(base, count * PAGE, &mut pages, OWNER, 0x53c7) }.unwrap();
    run(&mut heap, base);
}
