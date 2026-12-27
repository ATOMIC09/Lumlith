//! A free list over the places `0..capacity`: blocks of words and runs of bricks.

/// Which places of a buffer are free.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FreeList {
    capacity: u32,
    /// The free stretches as (start, length), sorted by start; no two touch.
    free: Vec<(u32, u32)>,
}

impl FreeList {
    pub fn new(capacity: u32) -> FreeList {
        let free = if capacity > 0 {
            vec![(0, capacity)]
        } else {
            Vec::new()
        };
        FreeList { capacity, free }
    }

    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    /// The free places altogether.
    pub fn free_total(&self) -> u32 {
        self.free.iter().map(|f| f.1).sum()
    }

    /// The free places at the end of the list.
    pub fn free_at_end(&self) -> u32 {
        let last = self.free.last().filter(|f| f.0 + f.1 == self.capacity);
        last.map_or(0, |f| f.1)
    }

    /// One stretch of `len` places, from the first free stretch that holds it.
    pub fn alloc(&mut self, len: u32) -> Option<u32> {
        let i = self.free.iter().position(|f| f.1 >= len)?;
        let start = self.free[i].0;
        self.free[i] = (start + len, self.free[i].1 - len);
        if self.free[i].1 == 0 {
            self.free.remove(i);
        }
        Some(start)
    }

    /// `len` places in as many stretches as it takes, lowest first; `None`, and nothing is taken,
    /// when there are not that many.
    pub fn alloc_runs(&mut self, len: u32) -> Option<Vec<(u32, u32)>> {
        if len > self.free_total() {
            return None;
        }
        let mut left = len;
        let mut runs = Vec::new();
        // Ends: `left` gets smaller every pass, as every free stretch has a length.
        while left > 0 {
            let (start, have) = self.free[0];
            let take = have.min(left);
            runs.push((start, take));
            left -= take;
            if take == have {
                self.free.remove(0);
            } else {
                self.free[0] = (start + take, have - take);
            }
        }
        Some(runs)
    }

    /// Gives back `len` places from `start`, which were taken.
    pub fn free(&mut self, start: u32, len: u32) {
        if len == 0 {
            return;
        }
        let i = self.free.partition_point(|f| f.0 < start);
        debug_assert!(i == 0 || self.free[i - 1].0 + self.free[i - 1].1 <= start);
        debug_assert!(i == self.free.len() || start + len <= self.free[i].0);
        self.free.insert(i, (start, len));
        if i + 1 < self.free.len() && start + len == self.free[i + 1].0 {
            self.free[i].1 += self.free.remove(i + 1).1;
        }
        if i > 0 && self.free[i - 1].0 + self.free[i - 1].1 == start {
            self.free[i - 1].1 += self.free.remove(i).1;
        }
    }

    /// Makes the list longer; the new places are free.
    pub fn grow(&mut self, capacity: u32) {
        if capacity > self.capacity {
            let old = self.capacity;
            self.capacity = capacity;
            self.free(old, capacity - old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FreeList;

    #[test]
    fn takes_and_merges() {
        let mut list = FreeList::new(100);
        assert_eq!(list.alloc(10), Some(0));
        assert_eq!(list.alloc(20), Some(10));
        assert_eq!(list.alloc(30), Some(30));
        assert_eq!(list.free_total(), 40);
        list.free(0, 10);
        list.free(30, 30);
        assert_eq!(list.free, [(0, 10), (30, 70)]);
        list.free(10, 20);
        assert_eq!(list.free, [(0, 100)]);
    }

    #[test]
    fn a_full_list_gives_nothing_and_reuses_what_comes_back() {
        let mut list = FreeList::new(30);
        assert_eq!(list.alloc(30), Some(0));
        assert_eq!(list.alloc(1), None);
        assert_eq!(list.alloc_runs(1), None);
        list.free(10, 10);
        assert_eq!(list.alloc(11), None);
        assert_eq!(list.alloc(10), Some(10));
        list.grow(50);
        assert_eq!((list.capacity(), list.alloc(20)), (50, Some(30)));
    }

    #[test]
    fn runs_cross_holes_and_take_all_or_nothing() {
        let mut list = FreeList::new(40);
        assert_eq!(list.alloc(40), Some(0));
        list.free(0, 5);
        list.free(10, 5);
        list.free(30, 10);
        assert_eq!(list.alloc_runs(21), None);
        assert_eq!(list.free_total(), 20);
        assert_eq!(list.alloc_runs(12), Some(vec![(0, 5), (10, 5), (30, 2)]));
        assert_eq!(list.free, [(32, 8)]);
        assert_eq!(list.alloc_runs(0), Some(vec![]));
    }
}
