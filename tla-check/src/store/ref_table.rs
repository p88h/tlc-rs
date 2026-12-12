// obsidian-vault/01-Architecture/FRONTIER-STORE.md
use std::cell::RefCell;

use super::wire::{put_var_u32, REF_INLINE_BASE, REF_INLINE_MAX, SLAB_REF_MAX, TAG_REF};

const REF_TABLE_SIZE: usize = 8_192;
const REF_TABLE_MASK: usize = REF_TABLE_SIZE - 1;
const REF_TABLE_INSERT_CAP: u32 = 6_144;

#[derive(Clone, Copy)]
struct RefSlot {
    gen: u32,
    ptr: usize,
    id: u32,
}

pub(super) struct SlabRefTable {
    gen: u32,
    next_id: u32,
    slots: Box<[RefSlot]>,
}

impl SlabRefTable {
    fn new() -> Self {
        Self {
            gen: 0,
            next_id: 0,
            slots: vec![
                RefSlot {
                    gen: 0,
                    ptr: 0,
                    id: 0,
                };
                REF_TABLE_SIZE
            ]
            .into_boxed_slice(),
        }
    }

    #[inline]
    pub(super) fn reset(&mut self) {
        self.next_id = 0;
        self.gen = self.gen.wrapping_add(1);
        if self.gen == 0 {
            self.gen = 1;
            for slot in self.slots.iter_mut() {
                slot.gen = 0;
            }
        }
    }

    #[inline]
    pub(super) fn can_define(&self) -> bool {
        self.next_id < SLAB_REF_MAX
    }

    #[inline]
    fn hash_ptr(ptr: usize) -> usize {
        ((ptr >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15usize) >> (usize::BITS - 13)) & REF_TABLE_MASK
    }

    #[inline]
    pub(super) fn lookup(&self, ptr: usize) -> Option<u32> {
        let mut idx = Self::hash_ptr(ptr);
        loop {
            let slot = self.slots[idx];
            if slot.gen != self.gen {
                return None;
            }
            if slot.ptr == ptr {
                return Some(slot.id);
            }
            idx = (idx + 1) & REF_TABLE_MASK;
        }
    }

    #[inline]
    pub(super) fn commit_defined(&mut self, ptr: usize) {
        let id = self.next_id;
        self.next_id += 1;
        if id >= REF_TABLE_INSERT_CAP {
            return;
        }
        let mut idx = Self::hash_ptr(ptr);
        loop {
            let slot = &mut self.slots[idx];
            if slot.gen != self.gen {
                *slot = RefSlot {
                    gen: self.gen,
                    ptr,
                    id,
                };
                return;
            }
            if slot.ptr == ptr {
                return;
            }
            idx = (idx + 1) & REF_TABLE_MASK;
        }
    }
}

thread_local! {
    static TLS_REF_TABLE: RefCell<SlabRefTable> = RefCell::new(SlabRefTable::new());
}

#[inline]
pub(super) fn with_tls_ref_table<R>(f: impl FnOnce(&mut SlabRefTable) -> R) -> R {
    TLS_REF_TABLE.with(|cell| {
        let mut table = cell.borrow_mut();
        table.reset();
        f(&mut table)
    })
}

#[inline]
pub(super) fn put_ref_id(buf: &mut Vec<u8>, id: u32) {
    if id <= REF_INLINE_MAX {
        buf.push(REF_INLINE_BASE + id as u8);
    } else {
        buf.push(TAG_REF);
        put_var_u32(buf, id);
    }
}
