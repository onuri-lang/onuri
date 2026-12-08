//! The simulated flash chip: pages of slots that fill in order, and erase counts.

/// The chip. A slot holds the number of the record in it, or nothing. Every page fills from
/// slot 0 up, so its records are its first `fill` slots.
#[derive(Debug, Clone)]
pub struct Chip {
    slots_per_page: usize,
    cells: Vec<Option<u32>>,
    erases: Vec<u32>,
}

impl Chip {
    pub fn new(pages: usize, slots_per_page: usize) -> Self {
        Chip {
            slots_per_page,
            cells: vec![None; pages * slots_per_page],
            erases: vec![0; pages],
        }
    }

    pub fn pages(&self) -> usize {
        self.erases.len()
    }

    pub fn slots_per_page(&self) -> usize {
        self.slots_per_page
    }

    pub fn page_of(&self, address: usize) -> usize {
        address / self.slots_per_page
    }

    fn page_cells(&self, page: usize) -> &[Option<u32>] {
        let start = page * self.slots_per_page;
        &self.cells[start..start + self.slots_per_page]
    }

    /// How many slots of the page hold a record.
    pub fn fill(&self, page: usize) -> usize {
        self.page_cells(page)
            .iter()
            .take_while(|cell| cell.is_some())
            .count()
    }

    pub fn is_empty(&self, page: usize) -> bool {
        self.fill(page) == 0
    }

    /// The page has records and room for more.
    pub fn is_open(&self, page: usize) -> bool {
        let fill = self.fill(page);
        fill > 0 && fill < self.slots_per_page
    }

    pub fn free_slots(&self, page: usize) -> usize {
        self.slots_per_page - self.fill(page)
    }

    /// The records of the page, from slot 0 up.
    pub fn records(&self, page: usize) -> impl Iterator<Item = u32> + '_ {
        self.page_cells(page).iter().map_while(|cell| *cell)
    }

    /// Every slot that holds a record, as (address, record), by address.
    pub fn occupied(&self) -> impl Iterator<Item = (usize, u32)> + '_ {
        self.cells
            .iter()
            .enumerate()
            .filter_map(|(address, cell)| cell.map(|record| (address, record)))
    }

    /// The records outside the page.
    pub fn records_outside(&self, page: usize) -> impl Iterator<Item = u32> + '_ {
        self.occupied()
            .filter(move |&(address, _)| self.page_of(address) != page)
            .map(|(_, record)| record)
    }

    /// The first slot that holds the record.
    pub fn find(&self, record: u32) -> Option<usize> {
        self.cells.iter().position(|&cell| cell == Some(record))
    }

    /// The first slot of the page that holds the record.
    pub fn find_in(&self, page: usize, record: u32) -> Option<usize> {
        self.page_cells(page)
            .iter()
            .position(|&cell| cell == Some(record))
            .map(|slot| page * self.slots_per_page + slot)
    }

    /// Writes the record into the page's next slot and returns its address. The page must have
    /// room.
    pub fn write(&mut self, page: usize, record: u32) -> usize {
        let address = page * self.slots_per_page + self.fill(page);
        self.cells[address] = Some(record);
        address
    }

    /// Empties every slot of the page and adds 1 to its erase count.
    pub fn erase(&mut self, page: usize) {
        let start = page * self.slots_per_page;
        for cell in &mut self.cells[start..start + self.slots_per_page] {
            *cell = None;
        }
        self.erases[page] += 1;
    }

    pub fn erase_count(&self, page: usize) -> u32 {
        self.erases[page]
    }

    pub fn lowest_count(&self) -> u32 {
        self.erases.iter().copied().min().unwrap_or(0)
    }

    /// The largest erase count minus the smallest.
    pub fn gap(&self) -> u32 {
        let highest = self.erases.iter().copied().max().unwrap_or(0);
        highest - self.lowest_count()
    }

    /// Would one more erase of the page keep the wear gap at most `max_gap`?
    pub fn can_erase(&self, page: usize, max_gap: u32) -> bool {
        let count = |p: usize| self.erases[p] + u32::from(p == page);
        let highest = (0..self.pages()).map(count).max().unwrap_or(0);
        let lowest = (0..self.pages()).map(count).min().unwrap_or(0);
        highest - lowest <= max_gap
    }
}
