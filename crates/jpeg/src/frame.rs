//! Writing a JPEG frame from quantized coefficients: the quantization
//! tables, the frame header, and the scans, sequential or progressive, each
//! with Huffman tables made for it. The encoder and the lossless optimizer
//! both write through this.

#![allow(
    clippy::arithmetic_side_effects,
    reason = "block counts and positions are bounded by the frame size, at most 65 535 × 65 535 \
              pixels"
)]

use rupamotion_image_core::{Error, Result};

use crate::dct::ZIGZAG;
use crate::entropy::{BitWriter, count, encode_block};
use crate::huffman::{Table, optimal};
use crate::markers::write_segment;
use crate::progressive::{Component, Scan, code_scan, scan_bits};

/// One component of a frame with its quantized coefficients.
pub(crate) struct FrameComponent {
    /// The component identifier written in the frame and scan headers.
    pub(crate) id: u8,
    /// Sampling factors: blocks per MCU across and down.
    pub(crate) sampling: (usize, usize),
    /// Which quantization table it uses.
    pub(crate) quantization: u8,
    /// Which Huffman table pair it uses: 0 or 1.
    pub(crate) table: usize,
    /// Quantized blocks in zigzag order, `blocks_across` to a row, padded
    /// to whole MCUs.
    pub(crate) blocks: Vec<[i16; 64]>,
    pub(crate) blocks_across: usize,
    pub(crate) blocks_down: usize,
    /// Blocks that hold image data: a scan of this component alone covers
    /// only those (T.81 §A.2.2).
    pub(crate) data_across: usize,
    pub(crate) data_down: usize,
}

impl FrameComponent {
    /// Appends the blocks of a scan of this component alone, as (`index`,
    /// block index).
    fn push_data_blocks(&self, index: usize, order: &mut Vec<(usize, usize)>) {
        for y in 0..self.data_down {
            order.extend((0..self.data_across).map(|x| (index, y * self.blocks_across + x)));
        }
    }
}

/// The components of a sequential scan, and its blocks in order, as
/// (component index, block index).
type SequentialScan<'a> = (Vec<&'a FrameComponent>, Vec<(usize, usize)>);

/// A frame ready to write.
pub(crate) struct Frame {
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) components: Vec<FrameComponent>,
    /// Quantization tables by identifier, in natural order.
    pub(crate) quantization: Vec<(u8, [u16; 64])>,
}

impl Frame {
    /// Blocks in each MCU of a scan of all components.
    fn mcu_blocks(&self) -> usize {
        self.components.iter().map(|c| c.sampling.0 * c.sampling.1).sum()
    }

    /// Whether one scan may hold all components: with several, an MCU has at
    /// most 10 blocks (T.81 §B.2.3).
    fn fits_one_scan(&self) -> bool {
        self.components.len() == 1 || self.mcu_blocks() <= 10
    }

    /// The order blocks are coded in a scan of all components: MCU by MCU,
    /// each component's blocks of the MCU in raster order. A single
    /// component is coded block by block over its data blocks.
    pub(crate) fn scan_order(&self) -> Result<Vec<(usize, usize)>> {
        let mut order = Vec::new();
        if let [only] = self.components.as_slice() {
            order
                .try_reserve_exact(only.data_across * only.data_down)
                .map_err(|_| Error::OutOfMemory)?;
            only.push_data_blocks(0, &mut order);
            return Ok(order);
        }
        let (mcus_across, mcus_down) = match self.components.first() {
            Some(c) => (c.blocks_across / c.sampling.0.max(1), c.blocks_down / c.sampling.1.max(1)),
            None => (0, 0),
        };
        order
            .try_reserve_exact(mcus_across * mcus_down * self.mcu_blocks())
            .map_err(|_| Error::OutOfMemory)?;
        for my in 0..mcus_down {
            for mx in 0..mcus_across {
                for (index, component) in self.components.iter().enumerate() {
                    let (h, v) = component.sampling;
                    for dy in 0..v {
                        for dx in 0..h {
                            order.push((
                                index,
                                (my * v + dy) * component.blocks_across + mx * h + dx,
                            ));
                        }
                    }
                }
            }
        }
        Ok(order)
    }

    /// The scans of a sequential file, as the components of each and the
    /// order of its blocks: one scan, or one for each component.
    fn sequential_scans(&self) -> Result<Vec<SequentialScan<'_>>> {
        if self.fits_one_scan() {
            return Ok(vec![(self.components.iter().collect(), self.scan_order()?)]);
        }
        let mut scans = Vec::new();
        for (index, component) in self.components.iter().enumerate() {
            let mut order = Vec::new();
            order
                .try_reserve_exact(component.data_across * component.data_down)
                .map_err(|_| Error::OutOfMemory)?;
            component.push_data_blocks(index, &mut order);
            scans.push((vec![component], order));
        }
        Ok(scans)
    }

    /// Whether every quantization table fits 8 bits, as baseline needs.
    fn eight_bit_tables(&self) -> bool {
        self.quantization.iter().all(|(_, table)| table.iter().all(|&q| q <= 255))
    }

    /// Appends the quantization tables.
    pub(crate) fn write_quantization(&self, out: &mut Vec<u8>) -> Result<()> {
        let mut payload = Vec::new();
        for (id, table) in &self.quantization {
            let wide = table.iter().any(|&q| q > 255);
            payload.push((u8::from(wide) << 4) | id);
            for &natural in &ZIGZAG {
                let q = table.get(natural).copied().unwrap_or(1);
                if wide {
                    payload.extend_from_slice(&q.to_be_bytes());
                } else {
                    payload.push(u8::try_from(q).unwrap_or(u8::MAX));
                }
            }
        }
        write_segment(out, 0xDB, &payload)
    }

    /// Start of frame with `marker`: SOF0 baseline, SOF1 extended or SOF2
    /// progressive.
    fn write_header(&self, out: &mut Vec<u8>, marker: u8) -> Result<()> {
        let mut payload = vec![8]; // sample precision
        payload.extend_from_slice(&self.height.to_be_bytes());
        payload.extend_from_slice(&self.width.to_be_bytes());
        payload.push(u8::try_from(self.components.len()).unwrap_or(3));
        for component in &self.components {
            let (h, v) = component.sampling;
            let factors = u8::try_from((h << 4) | v).unwrap_or(0x11);
            payload.extend_from_slice(&[component.id, factors, component.quantization]);
        }
        write_segment(out, marker, &payload)
    }

    /// The file after `header` (SOI and metadata) as sequential scans, one
    /// if possible, with optimal Huffman tables.
    pub(crate) fn sequential(&self, header: &[u8]) -> Result<Vec<u8>> {
        let scans = self.sequential_scans()?;
        // Two tables each: one for component class 0 (luminance), one for
        // class 1. Their statistics follow the scan, as DC values are coded
        // as differences.
        let mut freqs = [[[0_u32; 256]; 2]; 2];
        self.visit(scans.iter().flat_map(|(_, order)| order), |component, block, last| {
            let [luma, chroma] = &mut freqs;
            let [dc, ac] = if component.table == 1 { chroma } else { luma };
            count(block, last, dc, ac);
        });
        let classes = if self.components.iter().any(|c| c.table == 1) { 2 } else { 1 };
        let huffman: Vec<[Table; 2]> =
            freqs.iter().take(classes).map(|[dc, ac]| [optimal(dc), optimal(ac)]).collect();

        let mut out = header.to_vec();
        self.write_quantization(&mut out)?;
        self.write_header(&mut out, if self.eight_bit_tables() { 0xC0 } else { 0xC1 })?;
        let mut tables = Vec::new();
        for (id, pair) in (0_u8..).zip(&huffman) {
            for (class, table) in (0_u8..).zip(pair) {
                tables.push(((class << 4) | id, table));
            }
        }
        write_huffman(&mut out, &tables)?;
        for (components, order) in &scans {
            let mut scan = vec![u8::try_from(components.len()).unwrap_or(3)];
            for component in components {
                let table = u8::try_from(component.table).unwrap_or(0);
                scan.extend_from_slice(&[component.id, (table << 4) | table]);
            }
            // Spectral selection 0 to 63, no successive approximation.
            scan.extend_from_slice(&[0, 63, 0]);
            write_segment(&mut out, 0xDA, &scan)?;
            let mut writer = BitWriter::new(out);
            self.visit(order, |component, block, last| {
                if let Some([dc, ac]) = huffman.get(component.table) {
                    encode_block(&mut writer, block, last, dc, ac);
                }
            });
            out = writer.finish()?;
        }
        out.extend_from_slice(&[0xFF, 0xD9]);
        Ok(out)
    }

    /// Calls `f` with each block of `order`, its component, and the DC value
    /// of the component's block before (0 for its first).
    pub(crate) fn visit<'a>(
        &self,
        order: impl IntoIterator<Item = &'a (usize, usize)>,
        mut f: impl FnMut(&FrameComponent, &[i16; 64], i16),
    ) {
        let mut previous = vec![0_i16; self.components.len()];
        for &(index, at) in order {
            if let (Some(component), Some(last)) =
                (self.components.get(index), previous.get_mut(index))
                && let Some(block) = component.blocks.get(at)
            {
                f(component, block, *last);
                *last = block[0];
            }
        }
    }

    /// The components as the progressive coder sees them.
    fn views(&self) -> Vec<Component<'_>> {
        self.components
            .iter()
            .map(|c| Component {
                blocks: &c.blocks,
                blocks_across: c.blocks_across,
                data_across: c.data_across,
                data_down: c.data_down,
                table: c.table,
            })
            .collect()
    }

    /// The file after `header` as the progressive scans of `script`, each
    /// with its own tables.
    pub(crate) fn progressive(&self, header: &[u8], script: &[Scan]) -> Result<Vec<u8>> {
        let order = self.scan_order()?;
        let components = self.views();
        let mut out = header.to_vec();
        self.write_quantization(&mut out)?;
        self.write_header(&mut out, 0xC2)?;
        for scan in script {
            let coded = code_scan(scan, &components, &order)?;
            let tables: Vec<(u8, &Table)> =
                coded.tables.iter().map(|(id, class, table)| ((class << 4) | id, table)).collect();
            if !tables.is_empty() {
                write_huffman(&mut out, &tables)?;
            }
            let mut header = vec![u8::try_from(scan.components.len()).unwrap_or(1)];
            for &index in &scan.components {
                let component = self
                    .components
                    .get(index)
                    .ok_or(Error::Internal { reason: "JPEG scan names a missing component" })?;
                let table = u8::try_from(component.table).unwrap_or(0);
                header.extend_from_slice(&[component.id, (table << 4) | table]);
            }
            header.extend_from_slice(&[scan.start, scan.end, (scan.high << 4) | scan.low]);
            write_segment(&mut out, 0xDA, &header)?;
            out.try_reserve(coded.data.len()).map_err(|_| Error::OutOfMemory)?;
            out.extend_from_slice(&coded.data);
        }
        out.extend_from_slice(&[0xFF, 0xD9]);
        Ok(out)
    }

    /// Progressive scan scripts for this frame: the IJG library's default
    /// progression (with successive approximation), and spectral selection
    /// alone. Component 0 is treated as luminance, the others as chroma.
    pub(crate) fn scripts(&self) -> [Vec<Scan>; 2] {
        let all: Vec<usize> = (0..self.components.len()).collect();
        let chroma: Vec<usize> = (1..self.components.len()).collect();
        let interleave = self.fits_one_scan();
        let dc = |high: u8, low: u8| -> Vec<Scan> {
            if interleave {
                vec![Scan::new(all.clone(), 0, 0, high, low)]
            } else {
                all.iter().map(|&c| Scan::new(vec![c], 0, 0, high, low)).collect()
            }
        };
        let mut ijg = dc(0, 1);
        ijg.push(Scan::new(vec![0], 1, 5, 0, 2));
        ijg.extend(chroma.iter().rev().map(|&c| Scan::new(vec![c], 1, 63, 0, 1)));
        ijg.push(Scan::new(vec![0], 6, 63, 0, 2));
        ijg.push(Scan::new(vec![0], 1, 63, 2, 1));
        ijg.extend(dc(1, 0));
        ijg.extend(chroma.iter().rev().map(|&c| Scan::new(vec![c], 1, 63, 1, 0)));
        ijg.push(Scan::new(vec![0], 1, 63, 1, 0));

        let mut spectral = dc(0, 0);
        spectral.push(Scan::new(vec![0], 1, 5, 0, 0));
        spectral.push(Scan::new(vec![0], 6, 63, 0, 0));
        spectral.extend(chroma.iter().map(|&c| Scan::new(vec![c], 1, 63, 0, 0)));
        [ijg, spectral]
    }
}

impl Frame {
    /// A progressive script searched for this frame's coefficients: for each
    /// component, the frequency bands and bit planes whose scans cost least,
    /// and DC scans interleaved or not. A scan's size depends only on itself,
    /// so each choice is priced on its own (as mozjpeg's scan optimization
    /// does, with a search of our own).
    pub(crate) fn searched_script(&self) -> Result<Vec<Scan>> {
        let order = self.scan_order()?;
        let components = self.views();
        let cost = |scan: &Scan| scan_bits(scan, &components, &order);
        let all: Vec<usize> = (0..self.components.len()).collect();
        let interleave = self.components.len() > 1 && self.fits_one_scan();

        // DC: one scan for all components or one each, sent whole or with
        // its last bit in a refinement scan.
        let mut dc_options: Vec<(u64, Vec<Scan>, Vec<Scan>)> = Vec::new();
        let groups: Vec<Vec<Vec<usize>>> = if interleave {
            vec![vec![all.clone()], all.iter().map(|&c| vec![c]).collect()]
        } else {
            vec![all.iter().map(|&c| vec![c]).collect()]
        };
        for group in &groups {
            for low in 0..=1_u8 {
                let first: Vec<Scan> =
                    group.iter().map(|g| Scan::new(g.clone(), 0, 0, 0, low)).collect();
                let refine: Vec<Scan> = if low == 1 {
                    group.iter().map(|g| Scan::new(g.clone(), 0, 0, 1, 0)).collect()
                } else {
                    Vec::new()
                };
                let bits = first.iter().chain(&refine).map(&cost).sum();
                dc_options.push((bits, first, refine));
            }
        }
        let (_, dc_first, dc_refine) =
            dc_options.into_iter().min_by_key(|(bits, _, _)| *bits).unwrap_or_default();

        // AC of each component: the band whole or split in two, with the
        // first scans at point transform `low` and refinement scans of the
        // whole band down to 0.
        let mut first_scans = Vec::new();
        let mut refine_scans = Vec::new();
        for index in 0..self.components.len() {
            let splits: &[u8] = if index == 0 { &[0, 2, 3, 5, 8, 12] } else { &[0, 2, 5] };
            let mut best: Option<(u64, Vec<Scan>, Vec<Scan>)> = None;
            for &split in splits {
                for low in 0..=2_u8 {
                    let first: Vec<Scan> = if split == 0 {
                        vec![Scan::new(vec![index], 1, 63, 0, low)]
                    } else {
                        vec![
                            Scan::new(vec![index], 1, split, 0, low),
                            Scan::new(vec![index], split + 1, 63, 0, low),
                        ]
                    };
                    let refine: Vec<Scan> =
                        (0..low).rev().map(|l| Scan::new(vec![index], 1, 63, l + 1, l)).collect();
                    let bits = first.iter().chain(&refine).map(&cost).sum();
                    if best.as_ref().is_none_or(|(b, _, _)| bits < *b) {
                        best = Some((bits, first, refine));
                    }
                }
            }
            if let Some((_, first, refine)) = best {
                first_scans.extend(first);
                refine_scans.push(refine);
            }
        }
        // Order: DC, all first AC scans, then refinements by decreasing bit
        // plane, so that a progressive display sharpens evenly.
        let mut script = dc_first;
        script.extend(first_scans);
        let deepest = refine_scans.iter().map(Vec::len).max().unwrap_or(0);
        for step in 0..deepest {
            for refine in &refine_scans {
                let skip = deepest - refine.len();
                if step >= skip
                    && let Some(scan) = refine.get(step - skip)
                {
                    script.push(scan.clone());
                }
            }
            if step + 1 == deepest {
                script.extend(dc_refine.iter().cloned());
            }
        }
        if deepest == 0 {
            script.extend(dc_refine);
        }
        Ok(script)
    }
}

/// Appends a DHT segment with `tables`, as (class and id byte, table).
fn write_huffman(out: &mut Vec<u8>, tables: &[(u8, &Table)]) -> Result<()> {
    let mut payload = Vec::new();
    for (tag, table) in tables {
        payload.push(*tag);
        payload.extend_from_slice(&table.counts);
        payload.extend_from_slice(&table.symbols);
    }
    write_segment(out, 0xC4, &payload)
}
