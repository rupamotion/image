//! Reading a JPEG's quantized DCT coefficients without decoding pixels, for
//! lossless optimization: Huffman-coded sequential (baseline and extended,
//! 8-bit) and progressive files, with restart markers (ITU T.81 Annex F and
//! G). Arithmetic coding, 12-bit samples, lossless and hierarchical JPEG are
//! refused.
//!
//! Every result of the optimizer is decoded again by `zune-jpeg` and compared
//! with the original's pixels, so a misreading here can only cost the
//! optimization, never a changed image.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "positions are checked against the data, block indexes against the block counts, \
              and coefficient positions are zigzag indexes below 64"
)]

use rupamotion_image_core::{Error, LimitKind, Limits, Result};

use crate::dct::ZIGZAG;
use crate::frame::{Frame, FrameComponent};

/// Most scans read from one file, the decoder's own limit. Real files have a
/// few dozen at most.
const MAX_SCANS: usize = 100;

/// Blocks that scans may visit, as a multiple of the frame's own blocks and
/// for each byte of the file. An end-of-band run covers 32 767 blocks in a few
/// bits, so without a bound a tiny file could keep the reader busy for long.
/// The usual progressive scripts visit each block about six times.
const PASSES_PER_BLOCK: usize = 32;
const VISITS_PER_BYTE: usize = 8;

/// Bits a scan may read past its data. Some encoders lose the last byte;
/// more is missing data, which decodes to nothing useful.
const MAX_OVERRUN: u32 = 32;

fn malformed(reason: &'static str) -> Error {
    Error::Malformed { reason }
}

/// A Huffman table ready for decoding (T.81 §F.2.2.3).
#[derive(Clone)]
struct Decoding {
    /// Largest code of each length (1 to 16), or -1 if none.
    max_code: [i32; 17],
    /// First code of each length and its index among the symbols.
    first_code: [i32; 17],
    first_index: [usize; 17],
    symbols: Vec<u8>,
}

impl Decoding {
    fn new(counts: &[u8; 16], symbols: &[u8]) -> Result<Self> {
        let mut max_code = [-1_i32; 17];
        let mut first_code = [0_i32; 17];
        let mut first_index = [0_usize; 17];
        let (mut code, mut index) = (0_i32, 0_usize);
        for length in 1..=16 {
            let n = usize::from(counts[length - 1]);
            first_code[length] = code;
            first_index[length] = index;
            if n > 0 {
                code += i32::try_from(n).unwrap_or(0);
                index += n;
                max_code[length] = code - 1;
                if code > 1 << length {
                    return Err(malformed("JPEG Huffman table has too many codes"));
                }
            }
            code <<= 1;
        }
        if index != symbols.len() {
            return Err(malformed("JPEG Huffman table lists the wrong number of symbols"));
        }
        Ok(Self { max_code, first_code, first_index, symbols: symbols.to_vec() })
    }
}

/// Reads entropy-coded data: bits from the most significant, with stuffed
/// zero bytes removed. At a marker it stops and feeds zeros.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    buffer: u32,
    count: u32,
    /// The marker that ended the data, once reached.
    marker: Option<u8>,
    /// How many of the `count` bits, the last ones, are fed zeros, and how
    /// many such bits have been read.
    fed: u32,
    overrun: u32,
}

impl<'a> Bits<'a> {
    const fn new(data: &'a [u8], at: usize) -> Self {
        Self { data, at, buffer: 0, count: 0, marker: None, fed: 0, overrun: 0 }
    }

    fn fill(&mut self) {
        while self.count <= 24 {
            let mut byte = 0;
            if self.marker.is_none() {
                match self.data.get(self.at).copied() {
                    Some(0xFF) => match self.data.get(self.at + 1).copied() {
                        Some(0x00) => {
                            byte = 0xFF;
                            self.at += 2;
                        }
                        // Fill bytes before a marker.
                        Some(0xFF) => {
                            self.at += 1;
                            continue;
                        }
                        Some(marker) => self.marker = Some(marker),
                        None => self.marker = Some(0xD9),
                    },
                    Some(b) => {
                        byte = b;
                        self.at += 1;
                    }
                    None => self.marker = Some(0xD9),
                }
            }
            self.buffer |= u32::from(byte) << (24 - self.count);
            self.count += 8;
            if self.marker.is_some() {
                self.fed += 8;
            }
        }
    }

    fn bits(&mut self, n: u8) -> u32 {
        if n == 0 {
            return 0;
        }
        if self.count < u32::from(n) {
            self.fill();
        }
        let value = self.buffer >> (32 - u32::from(n));
        self.buffer <<= u32::from(n);
        self.count -= u32::from(n);
        if self.fed > self.count {
            self.overrun = self.overrun.saturating_add(self.fed - self.count);
            self.fed = self.count;
        }
        value
    }

    fn bit(&mut self) -> bool {
        self.bits(1) == 1
    }

    /// `n` bits as a signed value (T.81 §F.2.2.1, EXTEND).
    fn signed(&mut self, n: u8) -> i32 {
        if n == 0 {
            return 0;
        }
        let value = i32::try_from(self.bits(n)).unwrap_or(0);
        if value < 1 << (n - 1) { value - (1 << n) + 1 } else { value }
    }

    fn decode(&mut self, table: &Decoding) -> Result<u8> {
        let mut code = 0_i32;
        for length in 1..=16 {
            code = (code << 1) | i32::from(self.bit());
            if code <= table.max_code[length] {
                let index = table.first_index[length]
                    + usize::try_from(code - table.first_code[length]).unwrap_or(usize::MAX);
                return table.symbols.get(index).copied().ok_or(malformed("bad JPEG Huffman code"));
            }
        }
        Err(malformed("bad JPEG Huffman code"))
    }

    /// Goes past the restart marker that must follow; false if another
    /// marker or none is found.
    fn restart(&mut self) -> bool {
        self.buffer = 0;
        self.count = 0;
        self.fed = 0;
        if self.marker.is_none() {
            // Skip to the marker (only padding bits remain before it).
            while let Some(&b) = self.data.get(self.at) {
                if b == 0xFF && self.data.get(self.at + 1).is_some_and(|&m| m != 0) {
                    break;
                }
                self.at += 1;
            }
            while self.data.get(self.at) == Some(&0xFF) && self.data.get(self.at + 1) == Some(&0xFF)
            {
                self.at += 1;
            }
            self.marker = self.data.get(self.at + 1).copied();
        }
        match self.marker {
            Some(m) if (0xD0..=0xD7).contains(&m) => {
                self.at += 2;
                self.marker = None;
                true
            }
            _ => false,
        }
    }

    /// Where the entropy-coded data ended: at the marker that stopped it.
    fn end(&mut self) -> usize {
        if self.marker.is_none() {
            while let Some(&b) = self.data.get(self.at) {
                if b == 0xFF && self.data.get(self.at + 1).is_some_and(|&m| m != 0) {
                    break;
                }
                self.at += 1;
            }
        }
        self.at
    }
}

/// A component as the frame header declares it.
struct Declared {
    id: u8,
    sampling: (usize, usize),
    table: u8,
    /// The quantization table in force at its first scan.
    quantization: Option<[u16; 64]>,
    blocks: Vec<[i16; 64]>,
    blocks_across: usize,
    blocks_down: usize,
    data_across: usize,
    data_down: usize,
}

/// One scan's header.
struct ScanHeader {
    /// (component index, DC table, AC table).
    components: Vec<(usize, usize, usize)>,
    start: u8,
    end: u8,
    high: u8,
    low: u8,
}

/// Reads the coefficients of every component of `bytes`.
///
/// # Errors
///
/// [`Error::UnsupportedFeature`] for arithmetic coding, 12-bit samples,
/// lossless or hierarchical JPEG, or a height given only at the end (DNL);
/// [`Error::Malformed`] or [`Error::Truncated`] for damaged files; limits.
pub(crate) fn read(bytes: &[u8], limits: &Limits) -> Result<Frame> {
    if bytes.get(..2) != Some(&[0xFF, 0xD8]) {
        return Err(malformed("not a JPEG file"));
    }
    let mut quantization: [Option<[u16; 64]>; 4] = [None; 4];
    let mut huffman: [[Option<Decoding>; 4]; 2] = Default::default();
    let mut restart_interval = 0_usize;
    let mut frame: Option<(u16, u16, bool, Vec<Declared>)> = None;
    let mut at = 2;
    let (mut scans, mut visits) = (0_usize, 0_usize);
    loop {
        // Fill bytes may precede a marker.
        while bytes.get(at) == Some(&0xFF) && bytes.get(at + 1) == Some(&0xFF) {
            at += 1;
        }
        if bytes.get(at) != Some(&0xFF) {
            return Err(malformed("JPEG marker expected"));
        }
        let marker = *bytes.get(at + 1).ok_or(Error::Truncated)?;
        at += 2;
        if marker == 0xD9 {
            break;
        }
        if (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
            continue; // stray restart or TEM: no length
        }
        let length = bytes.get(at..at + 2).ok_or(Error::Truncated)?;
        let length = usize::from(u16::from_be_bytes([length[0], length[1]]));
        let payload = bytes.get(at + 2..at + length.max(2)).ok_or(Error::Truncated)?;
        at += length.max(2);
        match marker {
            0xDB => read_quantization(payload, &mut quantization)?,
            0xC4 => read_huffman(payload, &mut huffman)?,
            0xDD => {
                let interval = payload.get(..2).ok_or(Error::Truncated)?;
                restart_interval = usize::from(u16::from_be_bytes([interval[0], interval[1]]));
            }
            0xC0..=0xC2 => {
                if frame.is_some() {
                    return Err(malformed("JPEG has two frames"));
                }
                frame = Some(read_frame(payload, marker == 0xC2, limits)?);
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF | 0xCC => {
                return Err(Error::UnsupportedFeature {
                    feature: "lossless, hierarchical or arithmetic-coded JPEG",
                });
            }
            0xDC => {
                return Err(Error::UnsupportedFeature { feature: "JPEG height after the data" });
            }
            0xDA => {
                let Some((_, _, progressive, components)) = frame.as_mut() else {
                    return Err(malformed("JPEG scan before the frame"));
                };
                let scan = read_scan_header(payload, components, *progressive)?;
                for &(index, _, _) in &scan.components {
                    if let Some(component) = components.get_mut(index)
                        && component.quantization.is_none()
                    {
                        component.quantization =
                            quantization.get(usize::from(component.table)).copied().flatten();
                    }
                }
                scans += 1;
                visits = visits.saturating_add(scan_blocks(&scan, components));
                let blocks: usize = components.iter().map(|c| c.blocks.len()).sum();
                let most = blocks
                    .saturating_mul(PASSES_PER_BLOCK)
                    .saturating_add(bytes.len().saturating_mul(VISITS_PER_BYTE));
                if scans > MAX_SCANS || visits > most {
                    return Err(malformed("JPEG has too many scans"));
                }
                at = decode_scan(bytes, at, &scan, components, &huffman, restart_interval)?;
            }
            _ => {} // other segments are skipped
        }
    }
    let (width, height, _, declared) = frame.ok_or(malformed("JPEG without a frame"))?;
    finish(width, height, declared)
}

/// How many blocks a scan visits.
fn scan_blocks(scan: &ScanHeader, components: &[Declared]) -> usize {
    match scan.components.as_slice() {
        [(index, _, _)] => components[*index].data_across * components[*index].data_down,
        several => several.iter().map(|&(index, _, _)| components[index].blocks.len()).sum(),
    }
}

/// The frame for writing: quantization tables renumbered by content, so
/// that tables redefined between scans keep their own entries.
fn finish(width: u16, height: u16, declared: Vec<Declared>) -> Result<Frame> {
    let mut tables: Vec<[u16; 64]> = Vec::new();
    let mut components = Vec::new();
    for (index, component) in declared.into_iter().enumerate() {
        let table = component.quantization.ok_or(malformed("JPEG component never scanned"))?;
        let id = if let Some(id) = tables.iter().position(|t| *t == table) {
            id
        } else {
            tables.push(table);
            tables.len() - 1
        };
        components.push(FrameComponent {
            id: component.id,
            sampling: component.sampling,
            quantization: u8::try_from(id).unwrap_or(0),
            // The first component (luminance) gets its own Huffman tables.
            table: usize::from(index > 0),
            blocks: component.blocks,
            blocks_across: component.blocks_across,
            blocks_down: component.blocks_down,
            data_across: component.data_across,
            data_down: component.data_down,
        });
    }
    let quantization = (0_u8..).zip(tables).collect();
    Ok(Frame { width, height, components, quantization })
}

fn read_quantization(payload: &[u8], tables: &mut [Option<[u16; 64]>; 4]) -> Result<()> {
    let mut at = 0;
    while at < payload.len() {
        let tag = payload[at];
        let (wide, id) = (tag >> 4 != 0, usize::from(tag & 15));
        let size = if wide { 128 } else { 64 };
        let values = payload.get(at + 1..at + 1 + size).ok_or(Error::Truncated)?;
        let mut table = [0_u16; 64];
        for (k, &natural) in ZIGZAG.iter().enumerate() {
            table[natural] = if wide {
                u16::from_be_bytes([values[2 * k], values[2 * k + 1]])
            } else {
                u16::from(values[k])
            };
        }
        if table.contains(&0) {
            return Err(malformed("JPEG quantization table has a zero"));
        }
        *tables.get_mut(id).ok_or(malformed("JPEG quantization table id above 3"))? = Some(table);
        at += 1 + size;
    }
    Ok(())
}

fn read_huffman(payload: &[u8], tables: &mut [[Option<Decoding>; 4]; 2]) -> Result<()> {
    let mut at = 0;
    while at < payload.len() {
        let tag = payload[at];
        let (class, id) = (usize::from(tag >> 4), usize::from(tag & 15));
        let counts: [u8; 16] =
            payload.get(at + 1..at + 17).ok_or(Error::Truncated)?.try_into().unwrap_or([0; 16]);
        let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
        let symbols = payload.get(at + 17..at + 17 + total).ok_or(Error::Truncated)?;
        let slot = tables
            .get_mut(class)
            .and_then(|t| t.get_mut(id))
            .ok_or(malformed("JPEG Huffman table class or id out of range"))?;
        *slot = Some(Decoding::new(&counts, symbols)?);
        at += 17 + total;
    }
    Ok(())
}

fn read_frame(
    payload: &[u8],
    progressive: bool,
    limits: &Limits,
) -> Result<(u16, u16, bool, Vec<Declared>)> {
    let header = payload.get(..6).ok_or(Error::Truncated)?;
    if header[0] != 8 {
        return Err(Error::UnsupportedFeature { feature: "JPEG samples other than 8-bit" });
    }
    let height = u16::from_be_bytes([header[1], header[2]]);
    let width = u16::from_be_bytes([header[3], header[4]]);
    if height == 0 {
        return Err(Error::UnsupportedFeature { feature: "JPEG height after the data" });
    }
    limits.buffer_len(
        u32::from(width),
        u32::from(height),
        rupamotion_image_core::PixelFormat::Rgb8,
    )?;
    let count = usize::from(header[5]);
    if !(1..=4).contains(&count) {
        return Err(malformed("JPEG frame has an invalid number of components"));
    }
    let specs = payload.get(6..6 + 3 * count).ok_or(Error::Truncated)?;
    let mut declared = Vec::new();
    for spec in specs.as_chunks::<3>().0 {
        let (h, v) = (usize::from(spec[1] >> 4), usize::from(spec[1] & 15));
        if !(1..=4).contains(&h) || !(1..=4).contains(&v) || spec[2] > 3 {
            return Err(malformed("JPEG component has invalid sampling or table"));
        }
        if declared.iter().any(|d: &Declared| d.id == spec[0]) {
            return Err(malformed("JPEG components share an id"));
        }
        declared.push(Declared {
            id: spec[0],
            sampling: (h, v),
            table: spec[2],
            quantization: None,
            blocks: Vec::new(),
            blocks_across: 0,
            blocks_down: 0,
            data_across: 0,
            data_down: 0,
        });
    }
    let h_max = declared.iter().map(|d| d.sampling.0).max().unwrap_or(1);
    let v_max = declared.iter().map(|d| d.sampling.1).max().unwrap_or(1);
    let (w, hh) = (usize::from(width), usize::from(height));
    let mcus_across = w.div_ceil(8 * h_max);
    let mcus_down = hh.div_ceil(8 * v_max);
    let mut total = 0_u64;
    for d in &mut declared {
        let (h, v) = d.sampling;
        d.blocks_across = mcus_across * h;
        d.blocks_down = mcus_down * v;
        d.data_across = (w * h).div_ceil(h_max).div_ceil(8);
        d.data_down = (hh * v).div_ceil(v_max).div_ceil(8);
        total += u64::try_from(d.blocks_across * d.blocks_down).unwrap_or(u64::MAX) * 128;
    }
    if total > limits.max_alloc_bytes {
        return Err(Error::LimitExceeded(LimitKind::Memory));
    }
    for d in &mut declared {
        let n = d.blocks_across * d.blocks_down;
        d.blocks.try_reserve_exact(n).map_err(|_| Error::OutOfMemory)?;
        d.blocks.resize(n, [0; 64]);
    }
    Ok((width, height, progressive, declared))
}

fn read_scan_header(
    payload: &[u8],
    components: &[Declared],
    progressive: bool,
) -> Result<ScanHeader> {
    let count = usize::from(*payload.first().ok_or(Error::Truncated)?);
    if !(1..=4).contains(&count) {
        return Err(malformed("JPEG scan has an invalid number of components"));
    }
    let specs = payload.get(1..1 + 2 * count).ok_or(Error::Truncated)?;
    let mut list = Vec::new();
    for spec in specs.as_chunks::<2>().0 {
        let index = components
            .iter()
            .position(|c| c.id == spec[0])
            .ok_or(malformed("JPEG scan names an unknown component"))?;
        if list.iter().any(|&(i, _, _)| i == index) {
            return Err(malformed("JPEG scan names a component twice"));
        }
        list.push((index, usize::from(spec[1] >> 4), usize::from(spec[1] & 15)));
    }
    let tail = payload.get(1 + 2 * count..4 + 2 * count).ok_or(Error::Truncated)?;
    let scan = ScanHeader {
        components: list,
        start: tail[0],
        end: tail[1],
        high: tail[2] >> 4,
        low: tail[2] & 15,
    };
    let valid = if progressive {
        let dc = scan.start == 0 && scan.end == 0;
        let ac = scan.start >= 1 && scan.start <= scan.end && scan.end <= 63 && count == 1;
        (dc || ac) && scan.low <= 13 && (scan.high == 0 || scan.high == scan.low + 1)
    } else {
        scan.start == 0 && scan.end == 63 && scan.high == 0 && scan.low == 0
    };
    if !valid {
        return Err(malformed("JPEG scan has invalid spectral or approximation bounds"));
    }
    if count > 1 {
        let blocks: usize = scan
            .components
            .iter()
            .map(|&(i, _, _)| components[i].sampling.0 * components[i].sampling.1)
            .sum();
        if blocks > 10 {
            return Err(malformed("JPEG MCU of more than 10 blocks"));
        }
    }
    Ok(scan)
}

/// Decodes one scan's entropy-coded data from `at`; returns where it ends.
#[allow(
    clippy::too_many_lines,
    reason = "one scan's geometry, restarts and block loop read best together"
)]
fn decode_scan(
    bytes: &[u8],
    at: usize,
    scan: &ScanHeader,
    components: &mut [Declared],
    huffman: &[[Option<Decoding>; 4]; 2],
    restart_interval: usize,
) -> Result<usize> {
    let table = |class: usize, id: usize| -> Result<&Decoding> {
        huffman
            .get(class)
            .and_then(|t| t.get(id))
            .and_then(Option::as_ref)
            .ok_or(malformed("JPEG scan uses an undefined Huffman table"))
    };
    let dc_scan = scan.start == 0;
    // Tables each component of the scan needs.
    let mut tables = Vec::new();
    for &(index, dc, ac) in &scan.components {
        let dc_table = if dc_scan && scan.high == 0 { Some(table(0, dc)?) } else { None };
        let ac_table = if scan.end > 0 { Some(table(1, ac)?) } else { None };
        tables.push((index, dc_table, ac_table));
    }
    // Geometry of the scan: one component's data blocks, or whole MCUs.
    let single = match scan.components.as_slice() {
        [(index, _, _)] => {
            let c = &components[*index];
            Some((c.blocks_across, c.data_across, c.data_down))
        }
        _ => None,
    };
    let layout: Vec<(usize, usize, usize)> = scan
        .components
        .iter()
        .map(|&(index, _, _)| {
            let c = &components[index];
            (c.sampling.0, c.sampling.1, c.blocks_across)
        })
        .collect();
    let (mcus_across, mcus_down) = {
        let first = &components[scan.components[0].0];
        (first.blocks_across / first.sampling.0, first.blocks_down / first.sampling.1)
    };
    let mut bits = Bits::new(bytes, at);
    // Every scan codes something, even for an image without detail.
    bits.fill();
    if bits.fed == bits.count {
        return Err(malformed("JPEG scan without data"));
    }
    let mut predictions = vec![0_i32; scan.components.len()];
    let mut end_of_bands = 0_u32;
    let mut decode = |bits: &mut Bits<'_>,
                      end_of_bands: &mut u32,
                      predictions: &mut [i32],
                      slot: usize,
                      block_index: usize|
     -> Result<()> {
        if bits.overrun > MAX_OVERRUN {
            return Err(Error::Truncated);
        }
        let (index, dc_table, ac_table) = tables[slot];
        let block = components[index]
            .blocks
            .get_mut(block_index)
            .ok_or(malformed("JPEG block outside the frame"))?;
        if dc_scan {
            if scan.high == 0 {
                let dc_table = dc_table.ok_or(malformed("JPEG DC table missing"))?;
                let size = bits.decode(dc_table)?;
                if size > 11 {
                    return Err(malformed("JPEG DC difference too large"));
                }
                predictions[slot] += bits.signed(size);
                block[0] = clamp(predictions[slot] << scan.low)?;
            } else if bits.bit() {
                block[0] |= 1 << scan.low;
            }
            if scan.end == 0 {
                return Ok(());
            }
        }
        let ac_table = ac_table.ok_or(malformed("JPEG AC table missing"))?;
        if scan.high == 0 {
            decode_ac_first(bits, ac_table, block, scan, end_of_bands)
        } else {
            decode_ac_refine(bits, ac_table, block, scan, end_of_bands)
        }
    };
    // Restart markers come every `restart_interval` MCUs (blocks, in a scan
    // of one component), resetting the DC predictions and end-of-band runs.
    let restart = |bits: &mut Bits<'_>,
                   n: usize,
                   predictions: &mut [i32],
                   end_of_bands: &mut u32|
     -> Result<()> {
        if restart_interval > 0 && n > 0 && n.is_multiple_of(restart_interval) {
            if !bits.restart() {
                return Err(malformed("JPEG restart marker missing"));
            }
            predictions.fill(0);
            *end_of_bands = 0;
        }
        Ok(())
    };
    if let Some((across, data_across, data_down)) = single {
        for y in 0..data_down {
            for x in 0..data_across {
                restart(&mut bits, y * data_across + x, &mut predictions, &mut end_of_bands)?;
                decode(&mut bits, &mut end_of_bands, &mut predictions, 0, y * across + x)?;
            }
        }
    } else {
        for my in 0..mcus_down {
            for mx in 0..mcus_across {
                restart(&mut bits, my * mcus_across + mx, &mut predictions, &mut end_of_bands)?;
                for (slot, &(h, v, across)) in layout.iter().enumerate() {
                    for dy in 0..v {
                        for dx in 0..h {
                            let block_index = (my * v + dy) * across + mx * h + dx;
                            decode(
                                &mut bits,
                                &mut end_of_bands,
                                &mut predictions,
                                slot,
                                block_index,
                            )?;
                        }
                    }
                }
            }
        }
    }
    Ok(bits.end())
}

/// A coefficient value, refused if it cannot be an 8-bit JPEG's.
fn clamp(value: i32) -> Result<i16> {
    if value.abs() > 2047 {
        return Err(malformed("JPEG coefficient out of range"));
    }
    i16::try_from(value).map_err(|_| malformed("JPEG coefficient out of range"))
}

/// AC coefficients of a sequential scan, or of a first progressive scan of
/// a band (T.81 §F.2.2.2, §G.1.2.2).
fn decode_ac_first(
    bits: &mut Bits<'_>,
    table: &Decoding,
    block: &mut [i16; 64],
    scan: &ScanHeader,
    end_of_bands: &mut u32,
) -> Result<()> {
    if *end_of_bands > 0 {
        *end_of_bands -= 1;
        return Ok(());
    }
    let mut k = usize::from(scan.start.max(1));
    while k <= usize::from(scan.end) {
        let symbol = bits.decode(table)?;
        let (run, size) = (usize::from(symbol >> 4), symbol & 15);
        if size == 0 {
            if run == 15 {
                k += 16;
                continue;
            }
            if scan.start == 0 && run != 0 {
                return Err(malformed("JPEG end-of-band run in a sequential scan"));
            }
            // End of band, possibly for the next blocks too (progressive).
            *end_of_bands = (1 << run) + bits.bits(u8::try_from(run).unwrap_or(0)) - 1;
            break;
        }
        k += run;
        if k > usize::from(scan.end) || size > 10 {
            return Err(malformed("JPEG AC coefficient out of the band"));
        }
        block[k] = clamp(bits.signed(size) << scan.low)?;
        k += 1;
    }
    Ok(())
}

/// A refinement scan of a band (T.81 §G.1.2.3), as libjpeg reads it.
fn decode_ac_refine(
    bits: &mut Bits<'_>,
    table: &Decoding,
    block: &mut [i16; 64],
    scan: &ScanHeader,
    end_of_bands: &mut u32,
) -> Result<()> {
    let plus = 1_i16 << scan.low;
    let minus = -plus;
    let end = usize::from(scan.end);
    let refine = |bits: &mut Bits<'_>, coefficient: &mut i16| {
        if bits.bit() && *coefficient & plus == 0 {
            *coefficient += if *coefficient >= 0 { plus } else { minus };
        }
    };
    let mut k = usize::from(scan.start);
    if *end_of_bands == 0 {
        while k <= end {
            let symbol = bits.decode(table)?;
            let mut run = i32::from(symbol >> 4);
            let size = symbol & 15;
            let mut value = 0;
            if size != 0 {
                value = if bits.bit() { plus } else { minus };
            } else if run != 15 {
                *end_of_bands = (1 << run) + bits.bits(u8::try_from(run).unwrap_or(0));
                break;
            }
            while k <= end {
                if block[k] != 0 {
                    refine(bits, &mut block[k]);
                } else {
                    run -= 1;
                    if run < 0 {
                        break;
                    }
                }
                k += 1;
            }
            if value != 0 {
                if k > end {
                    return Err(malformed("JPEG refinement past the band"));
                }
                block[k] = value;
            }
            k += 1;
        }
    }
    if *end_of_bands > 0 {
        // Runs mostly cover blocks that are still empty, which this check
        // passes over much faster than the loop.
        let band = &mut block[k..=end];
        if band.iter().fold(0, |bits, c| bits | c) != 0 {
            for coefficient in band.iter_mut().filter(|c| **c != 0) {
                refine(bits, coefficient);
            }
        }
        *end_of_bands -= 1;
    }
    Ok(())
}
