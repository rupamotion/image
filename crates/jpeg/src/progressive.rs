//! Progressive JPEG (ITU T.81 §G): the coefficients are sent in several
//! scans, by frequency band (spectral selection) and by bit plane (successive
//! approximation). Runs of empty blocks then code as one symbol, and every
//! scan gets Huffman tables of its own, which makes most photographs smaller
//! than a baseline file with optimal tables.

#![allow(
    clippy::arithmetic_side_effects,
    reason = "bit counts and run lengths stay small; coefficients are within ±2047"
)]

use rupamotion_image_core::Result;

use crate::entropy::{BitWriter, category};
use crate::huffman::{Table, optimal};

/// One scan: which components, which coefficients (zigzag `start..=end`),
/// and which bit planes: `low` is the point transform, and `high` the one of
/// the scan before for the same coefficients (0 for a first scan).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Scan {
    pub(crate) components: Vec<usize>,
    pub(crate) start: u8,
    pub(crate) end: u8,
    pub(crate) high: u8,
    pub(crate) low: u8,
}

impl Scan {
    pub(crate) const fn new(components: Vec<usize>, start: u8, end: u8, high: u8, low: u8) -> Self {
        Self { components, start, end, high, low }
    }
}

/// What a scan codes: Huffman symbols of a table, and raw bits.
enum Event {
    Symbol(usize, u8),
    Bits(u32, u8),
}

/// A component's blocks as a scan of it alone visits them.
pub(crate) struct Component<'a> {
    /// Quantized blocks in zigzag order, `blocks_across` to a row.
    pub(crate) blocks: &'a [[i16; 64]],
    pub(crate) blocks_across: usize,
    /// Blocks holding image data, across and down: a scan of one component
    /// covers only those (T.81 §A.2.2), not the padding of whole MCUs.
    pub(crate) data_across: usize,
    pub(crate) data_down: usize,
    /// Which Huffman table pair it uses: 0 for luminance, 1 for chrominance.
    pub(crate) table: usize,
}

/// Visits the events of one scan. `order` is the interleaved block order, as
/// (component, block index), for scans of several components.
fn events(
    scan: &Scan,
    components: &[Component<'_>],
    order: &[(usize, usize)],
    emit: &mut impl FnMut(Event),
) {
    if scan.start == 0 {
        let mut previous = vec![0_i32; components.len()];
        let visit = |component: usize, at: usize, emit: &mut dyn FnMut(Event)| {
            let Some(block) = components.get(component).and_then(|c| c.blocks.get(at)) else {
                return;
            };
            let dc = i32::from(block[0]);
            if scan.high > 0 {
                // Refinement: the next bit of the DC value.
                emit(Event::Bits(u32::from((dc >> scan.low) & 1 == 1), 1));
                return;
            }
            let value = dc >> scan.low;
            let Some(last) = previous.get_mut(component) else { return };
            let diff = value - *last;
            *last = value;
            let size = category(diff);
            let table = components.get(component).map_or(0, |c| c.table);
            emit(Event::Symbol(table * 2, size));
            emit(Event::Bits(magnitude(diff, size), size));
        };
        let mut visit = visit;
        if scan.components.len() > 1 {
            for &(component, at) in order {
                if scan.components.contains(&component) {
                    visit(component, at, emit);
                }
            }
        } else if let Some(&component) = scan.components.first() {
            for at in data_blocks(components.get(component)) {
                visit(component, at, emit);
            }
        }
        return;
    }
    let Some(&index) = scan.components.first() else { return };
    let Some(component) = components.get(index) else { return };
    let table = component.table * 2 + 1;
    if scan.high == 0 {
        ac_first(scan, component, table, emit);
    } else {
        ac_refine(scan, component, table, emit);
    }
}

/// Indexes of a component's blocks that hold image data, in raster order.
fn data_blocks(component: Option<&Component<'_>>) -> impl Iterator<Item = usize> {
    let (across, data_across, data_down) =
        component.map_or((0, 0, 0), |c| (c.blocks_across, c.data_across, c.data_down));
    (0..data_down).flat_map(move |y| (0..data_across).map(move |x| y * across + x))
}

/// The `size` low bits that code `value` after its category.
#[allow(clippy::cast_sign_loss, reason = "masked to the category's bits")]
const fn magnitude(value: i32, size: u8) -> u32 {
    let bits = if value < 0 { value.wrapping_sub(1) } else { value };
    (bits as u32) & (1_u32 << size).wrapping_sub(1)
}

/// Codes a run of `run` blocks with nothing left in the band (`EOBn`).
fn end_of_bands(run: &mut u32, table: usize, emit: &mut impl FnMut(Event)) {
    if *run == 0 {
        return;
    }
    let bits = category(i32::try_from(*run).unwrap_or(0x7FFF)) - 1;
    emit(Event::Symbol(table, bits << 4));
    emit(Event::Bits(*run, bits));
    *run = 0;
}

/// The first scan of a band of AC coefficients (T.81 §G.1.2.2).
fn ac_first(scan: &Scan, component: &Component<'_>, table: usize, emit: &mut impl FnMut(Event)) {
    let mut run_of_blocks = 0_u32;
    for at in data_blocks(Some(component)) {
        let Some(block) = component.blocks.get(at) else { continue };
        let mut zeros = 0_u8;
        for k in usize::from(scan.start)..=usize::from(scan.end) {
            let coefficient = i32::from(block.get(k).copied().unwrap_or(0));
            let shifted = coefficient.abs() >> scan.low;
            if shifted == 0 {
                zeros += 1;
                continue;
            }
            end_of_bands(&mut run_of_blocks, table, emit);
            while zeros > 15 {
                emit(Event::Symbol(table, 0xF0));
                zeros -= 16;
            }
            let value = if coefficient < 0 { -shifted } else { shifted };
            let size = category(value);
            emit(Event::Symbol(table, (zeros << 4) | size));
            emit(Event::Bits(magnitude(value, size), size));
            zeros = 0;
        }
        if zeros > 0 {
            run_of_blocks += 1;
            if run_of_blocks == 0x7FFF {
                end_of_bands(&mut run_of_blocks, table, emit);
            }
        }
    }
    end_of_bands(&mut run_of_blocks, table, emit);
}

/// A refinement scan of a band (T.81 §G.1.2.3): one more bit of each
/// coefficient. Coefficients that were zero and now become ±1 are coded as
/// run/size symbols; those already nonzero get a correction bit, sent after
/// the next symbol.
fn ac_refine(scan: &Scan, component: &Component<'_>, table: usize, emit: &mut impl FnMut(Event)) {
    // Blocks in the pending end-of-bands run, and their correction bits.
    let mut run_of_blocks = 0_u32;
    let mut run_bits: Vec<u8> = Vec::new();
    let flush = |run: &mut u32, bits: &mut Vec<u8>, emit: &mut dyn FnMut(Event)| {
        if *run == 0 {
            return;
        }
        let size = category(i32::try_from(*run).unwrap_or(0x7FFF)) - 1;
        emit(Event::Symbol(table, size << 4));
        emit(Event::Bits(*run, size));
        *run = 0;
        for &bit in bits.iter() {
            emit(Event::Bits(u32::from(bit), 1));
        }
        bits.clear();
    };
    let mut pending: Vec<u8> = Vec::new();
    for at in data_blocks(Some(component)) {
        let Some(block) = component.blocks.get(at) else { continue };
        let band = usize::from(scan.start)..=usize::from(scan.end);
        let magnitudes: Vec<i32> = band
            .clone()
            .map(|k| i32::from(block.get(k).copied().unwrap_or(0)).abs() >> scan.low)
            .collect();
        // The last coefficient that becomes nonzero in this bit plane.
        let last_new = magnitudes.iter().rposition(|&m| m == 1);
        let mut zeros = 0_u8;
        pending.clear();
        for (i, (&m, k)) in magnitudes.iter().zip(band).enumerate() {
            if m == 0 {
                zeros += 1;
                continue;
            }
            // Runs of 16 zeros are coded only if a new coefficient follows;
            // otherwise the end-of-bands code covers them.
            while zeros > 15 && last_new.is_some_and(|last| i <= last) {
                flush(&mut run_of_blocks, &mut run_bits, emit);
                emit(Event::Symbol(table, 0xF0));
                zeros -= 16;
                for &bit in &pending {
                    emit(Event::Bits(u32::from(bit), 1));
                }
                pending.clear();
            }
            if m > 1 {
                pending.push(u8::from(m & 1 == 1));
                continue;
            }
            flush(&mut run_of_blocks, &mut run_bits, emit);
            emit(Event::Symbol(table, (zeros << 4) | 1));
            let negative = block.get(k).is_some_and(|&c| c < 0);
            emit(Event::Bits(u32::from(!negative), 1));
            for &bit in &pending {
                emit(Event::Bits(u32::from(bit), 1));
            }
            pending.clear();
            zeros = 0;
        }
        if zeros > 0 || !pending.is_empty() {
            run_of_blocks += 1;
            run_bits.extend_from_slice(&pending);
            // Bound the buffered bits as libjpeg does (MAX_CORR_BITS 1000).
            if run_of_blocks == 0x7FFF || run_bits.len() > 1000 - 64 + 1 {
                flush(&mut run_of_blocks, &mut run_bits, emit);
            }
        }
    }
    flush(&mut run_of_blocks, &mut run_bits, emit);
}

/// Approximate bits of a scan coded with tables made for it: its symbols at
/// their code lengths, extra bits, and the tables' size. Byte stuffing is
/// left out. Each scan's size depends only on itself, so a script's size is
/// the sum of its scans'.
pub(crate) fn scan_bits(
    scan: &Scan,
    components: &[Component<'_>],
    order: &[(usize, usize)],
) -> u64 {
    let mut freqs = [[0_u32; 256]; 4];
    let mut extra = 0_u64;
    events(scan, components, order, &mut |event| match event {
        Event::Symbol(slot, symbol) => {
            if let Some(f) = freqs.get_mut(slot).and_then(|t| t.get_mut(usize::from(symbol))) {
                *f = f.saturating_add(1);
            }
        }
        Event::Bits(_, count) => extra += u64::from(count),
    });
    let mut bits = extra;
    for counts in freqs.iter().filter(|c| c.iter().any(|&n| n > 0)) {
        let table = optimal(counts);
        // 17 bytes of lengths, one per symbol.
        bits += 8 * (17 + table.symbols.len() as u64);
        bits += counts
            .iter()
            .zip(&table.codes)
            .map(|(&n, &(_, length))| u64::from(n) * u64::from(length))
            .sum::<u64>();
    }
    bits
}

/// One coded scan: the Huffman tables it defines, by id and class, and its data.
pub(crate) struct CodedScan {
    pub(crate) tables: Vec<(u8, u8, Table)>,
    pub(crate) data: Vec<u8>,
}

/// Codes a scan with Huffman tables made for it.
pub(crate) fn code_scan(
    scan: &Scan,
    components: &[Component<'_>],
    order: &[(usize, usize)],
) -> Result<CodedScan> {
    // Tables by slot: 0 luminance DC, 1 luminance AC, 2 and 3 chrominance.
    let mut freqs = [[0_u32; 256]; 4];
    events(scan, components, order, &mut |event| {
        if let Event::Symbol(slot, symbol) = event
            && let Some(f) = freqs.get_mut(slot).and_then(|t| t.get_mut(usize::from(symbol)))
        {
            *f = f.saturating_add(1);
        }
    });
    let mut tables: Vec<(u8, u8, Table)> = Vec::new();
    let mut by_slot: [Option<Table>; 4] = [None, None, None, None];
    for (slot, counts) in freqs.iter().enumerate() {
        if counts.iter().any(|&c| c > 0) {
            let table = optimal(counts);
            let (id, class) =
                (u8::try_from(slot / 2).unwrap_or(0), u8::try_from(slot % 2).unwrap_or(0));
            tables.push((id, class, table.clone()));
            if let Some(entry) = by_slot.get_mut(slot) {
                *entry = Some(table);
            }
        }
    }
    let mut writer = BitWriter::new(Vec::new());
    events(scan, components, order, &mut |event| match event {
        Event::Symbol(slot, symbol) => {
            let code = by_slot
                .get(slot)
                .and_then(Option::as_ref)
                .and_then(|t| t.codes.get(usize::from(symbol)).copied())
                .unwrap_or((0, 0));
            writer.put(u32::from(code.0), code.1);
        }
        Event::Bits(value, count) => writer.put(value, count),
    });
    Ok(CodedScan { tables, data: writer.finish()? })
}
