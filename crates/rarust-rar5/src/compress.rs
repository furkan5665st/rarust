use std::cmp;

pub const HUFF_BC: usize = 20;
pub const HUFF_NC: usize = 306;
pub const HUFF_DC: usize = 64;
pub const HUFF_LDC: usize = 16;
pub const HUFF_RC: usize = 44;
pub const TOTAL_SYMBOLS: usize = HUFF_NC + HUFF_DC + HUFF_LDC + HUFF_RC;
const MAX_CODE_LEN: usize = 15;
const MAX_SLOT_LEN: usize = 4097;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionMethod {
    Store = 0,
    Fastest = 1,
    Fast = 2,
    Normal = 3,
    Good = 4,
    Best = 5,
}

impl CompressionMethod {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Store,
            1 => Self::Fastest,
            2 => Self::Fast,
            3 => Self::Normal,
            4 => Self::Good,
            _ => Self::Best,
        }
    }

    fn max_chain_len(self) -> usize {
        match self {
            Self::Store => 0,
            Self::Fastest => 4,
            Self::Fast => 12,
            Self::Normal => 32,
            Self::Good => 64,
            Self::Best => 128,
        }
    }

    fn lazy_matches(self) -> bool {
        matches!(self, Self::Normal | Self::Good | Self::Best)
    }
}

pub fn encode_compression_info(method: CompressionMethod, dict_size: usize, solid: bool) -> u64 {
    let mut raw: u64 = 0;
    if solid {
        raw |= 1 << 6;
    }
    raw |= ((method as u64) & 0x07) << 7;
    if method != CompressionMethod::Store {
        let code = dict_size_to_code(dict_size);
        raw |= (u64::from(code) & 0x0F) << 10;
    }
    raw
}

pub fn dict_size_to_code(dict_size: usize) -> u8 {
    let base = 128usize * 1024;
    if dict_size <= base {
        return 0;
    }
    let mut s = base;
    let mut code = 0u8;
    while s < dict_size && code < 14 {
        s <<= 1;
        code += 1;
    }
    code
}

pub fn normalize_dict_size(dict_size: usize) -> usize {
    let code = dict_size_to_code(dict_size);
    (128usize * 1024) << code
}

struct BitWriter {
    bytes: Vec<u8>,
    cur: u8,
    bit_pos: u8,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            cur: 0,
            bit_pos: 0,
        }
    }

    #[inline]
    fn write_bits(&mut self, val: u64, count: u8) {
        if count == 0 {
            return;
        }
        let mut remaining = count;
        while remaining > 0 {
            let space = 8 - self.bit_pos;
            let take = remaining.min(space);
            let shift = remaining - take;
            let bits = ((val >> shift) & ((1u64 << take) - 1)) as u8;
            self.cur |= bits << (space - take);
            self.bit_pos += take;
            remaining -= take;
            if self.bit_pos == 8 {
                self.bytes.push(self.cur);
                self.cur = 0;
                self.bit_pos = 0;
            }
        }
    }

    fn finish(mut self) -> (Vec<u8>, u8) {
        if self.bytes.is_empty() && self.bit_pos == 0 {
            return (self.bytes, 0);
        }
        if self.bit_pos > 0 {
            self.bytes.push(self.cur);
            (self.bytes, self.bit_pos)
        } else {
            (self.bytes, 8)
        }
    }
}

fn compute_bit_lengths(freqs: &[u64], max_len: usize) -> Vec<u8> {
    let n = freqs.len();
    let mut lengths = vec![0u8; n];
    let active: Vec<(usize, u64)> = freqs
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, f)| f > 0)
        .collect();

    if active.is_empty() {
        return lengths;
    }
    if active.len() == 1 {
        lengths[active[0].0] = 1;
        return lengths;
    }

    #[derive(Clone)]
    struct Node {
        weight: u64,
        syms: Vec<usize>,
    }

    let mut leaves: Vec<Node> = active
        .iter()
        .map(|&(sym, f)| Node {
            weight: f,
            syms: vec![sym],
        })
        .collect();
    leaves.sort_by_key(|n| n.weight);

    let mut current: Vec<Node> = Vec::new();
    for _ in 0..max_len {
        let mut merged = Vec::with_capacity(leaves.len() + current.len() / 2);
        let mut li = 0usize;
        let mut pi = 0usize;
        let pair_count = current.len() / 2;

        while li < leaves.len() || pi < pair_count {
            let take_leaf = if pi >= pair_count {
                true
            } else if li >= leaves.len() {
                false
            } else {
                let pw = current[2 * pi].weight.saturating_add(current[2 * pi + 1].weight);
                leaves[li].weight <= pw
            };

            if take_leaf {
                merged.push(leaves[li].clone());
                li += 1;
            } else {
                let mut syms = current[2 * pi].syms.clone();
                syms.extend_from_slice(&current[2 * pi + 1].syms);
                let weight = current[2 * pi].weight.saturating_add(current[2 * pi + 1].weight);
                merged.push(Node { weight, syms });
                pi += 1;
            }
        }
        current = merged;
    }

    let take_count = 2 * active.len() - 2;
    for node in current.into_iter().take(take_count) {
        for sym in node.syms {
            lengths[sym] += 1;
        }
    }

    lengths
}

fn build_canonical_codes(lengths: &[u8]) -> Vec<(u32, u8)> {
    let mut bl_count = [0u32; MAX_CODE_LEN + 1];
    for &l in lengths {
        if l > 0 {
            bl_count[l as usize] += 1;
        }
    }
    let mut next_code = [0u32; MAX_CODE_LEN + 1];
    let mut code = 0u32;
    for bits in 1..=MAX_CODE_LEN {
        code = (code + bl_count[bits - 1]) << 1;
        next_code[bits] = code;
    }
    let mut out = vec![(0u32, 0u8); lengths.len()];
    for (sym, &l) in lengths.iter().enumerate() {
        if l > 0 {
            out[sym] = (next_code[l as usize], l);
            next_code[l as usize] += 1;
        }
    }
    out
}

#[derive(Clone, Copy)]
enum Token {
    Literal(u8),
    RepeatLast,
    RepeatDist {
        cache_idx: usize,
        length: usize,
    },
    Match {
        length_slot: usize,
        len_extra_val: u64,
        len_extra_bits: u8,
        dist_code: usize,
        dist_high_val: u64,
        dist_high_bits: u8,
        dist_low_sym: Option<u8>,
    },
}

fn encode_length_slot(slot_len: usize) -> (usize, u64, u8) {
    debug_assert!((2..=MAX_SLOT_LEN).contains(&slot_len));
    if slot_len < 10 {
        (slot_len - 2, 0, 0)
    } else {
        let target = slot_len - 2;
        let msb = (usize::BITS - 1 - target.leading_zeros()) as usize;
        let lbits = msb - 2;
        let sub = (target >> lbits) & 3;
        let slot = (lbits + 1) * 4 + sub;
        let base = 2 + ((4 | sub) << lbits);
        let extra = (slot_len - base) as u64;
        (slot, extra, lbits as u8)
    }
}

fn encode_distance_parts(distance: usize) -> (usize, u64, u8, Option<u8>) {
    debug_assert!(distance >= 1);
    if distance <= 4 {
        return (distance - 1, 0, 0, None);
    }
    let d = distance - 1;
    let msb = (usize::BITS - 1 - d.leading_zeros()) as usize;
    let num_bits = msb - 1;
    let sub = (d >> num_bits) & 1;
    let dist_code = (num_bits + 1) * 2 + sub;
    let base = (2 | sub) << num_bits;
    let extra = (d - base) as u64;
    if num_bits >= 4 {
        let high_bits = (num_bits - 4) as u8;
        let high_val = extra >> 4;
        let low_sym = (extra & 0x0F) as u8;
        (dist_code, high_val, high_bits, Some(low_sym))
    } else {
        (dist_code, extra, num_bits as u8, None)
    }
}

#[inline]
fn distance_length_adj(distance: usize) -> usize {
    (distance > 0x100) as usize
        + (distance > 0x2000) as usize
        + (distance > 0x40000) as usize
}

pub struct Rar5LzEncoder {
    dict_size: usize,
    method: CompressionMethod,
    history: Vec<u8>,
    dist_cache: [usize; 4],
    last_length: usize,
}

impl Rar5LzEncoder {
    pub fn new(method: CompressionMethod, dict_size: usize) -> Self {
        let dict_size = normalize_dict_size(dict_size);
        Self {
            dict_size,
            method,
            history: Vec::new(),
            dist_cache: [usize::MAX; 4],
            last_length: 0,
        }
    }

    pub fn dict_size(&self) -> usize {
        self.dict_size
    }

    pub fn reset(&mut self) {
        self.history.clear();
        self.dist_cache = [usize::MAX; 4];
        self.last_length = 0;
    }

    pub fn compress_file(&mut self, input: &[u8]) -> Vec<u8> {
        if self.method == CompressionMethod::Store {
            return input.to_vec();
        }
        if input.is_empty() {
            return Vec::new();
        }

        const BLOCK_INPUT_LIMIT: usize = 512 * 1024;
        let mut out = Vec::new();
        let mut offset = 0usize;
        while offset < input.len() {
            let end = (offset + BLOCK_INPUT_LIMIT).min(input.len());
            let is_last = end == input.len();
            let block_bytes = self.compress_block(&input[offset..end], is_last);
            out.extend_from_slice(&block_bytes);
            offset = end;
        }
        out
    }

    fn compress_block(&mut self, chunk: &[u8], is_last: bool) -> Vec<u8> {
        let base_pos = self.history.len();
        self.history.extend_from_slice(chunk);

        let tokens = self.tokenize_lz(base_pos, chunk.len());

        if self.history.len() > self.dict_size.saturating_mul(2) {
            let drop_len = self.history.len() - self.dict_size;
            self.history.drain(..drop_len);
        }

        let mut nc_freq = [0u64; HUFF_NC];
        let mut dc_freq = [0u64; HUFF_DC];
        let mut ldc_freq = [0u64; HUFF_LDC];
        let mut rc_freq = [0u64; HUFF_RC];

        for tok in &tokens {
            match *tok {
                Token::Literal(b) => nc_freq[b as usize] += 1,
                Token::RepeatLast => nc_freq[257] += 1,
                Token::RepeatDist { cache_idx, length } => {
                    nc_freq[258 + cache_idx] += 1;
                    let (rslot, _, _) = encode_length_slot(length);
                    rc_freq[rslot] += 1;
                }
                Token::Match {
                    length_slot,
                    dist_code,
                    dist_low_sym,
                    ..
                } => {
                    nc_freq[262 + length_slot] += 1;
                    dc_freq[dist_code] += 1;
                    if let Some(low) = dist_low_sym {
                        ldc_freq[low as usize] += 1;
                    }
                }
            }
        }

        let nc_lens = compute_bit_lengths(&nc_freq, MAX_CODE_LEN);
        let dc_lens = compute_bit_lengths(&dc_freq, MAX_CODE_LEN);
        let ldc_lens = compute_bit_lengths(&ldc_freq, MAX_CODE_LEN);
        let rc_lens = compute_bit_lengths(&rc_freq, MAX_CODE_LEN);

        let nc_codes = build_canonical_codes(&nc_lens);
        let dc_codes = build_canonical_codes(&dc_lens);
        let ldc_codes = build_canonical_codes(&ldc_lens);
        let rc_codes = build_canonical_codes(&rc_lens);

        let mut all_lens = Vec::with_capacity(TOTAL_SYMBOLS);
        all_lens.extend_from_slice(&nc_lens);
        all_lens.extend_from_slice(&dc_lens);
        all_lens.extend_from_slice(&ldc_lens);
        all_lens.extend_from_slice(&rc_lens);

        let mut bw = BitWriter::new();
        Self::write_tables(&mut bw, &all_lens);

        for tok in &tokens {
            match *tok {
                Token::Literal(b) => {
                    let (c, l) = nc_codes[b as usize];
                    bw.write_bits(u64::from(c), l);
                }
                Token::RepeatLast => {
                    let (c, l) = nc_codes[257];
                    bw.write_bits(u64::from(c), l);
                }
                Token::RepeatDist { cache_idx, length } => {
                    let (c, l) = nc_codes[258 + cache_idx];
                    bw.write_bits(u64::from(c), l);
                    let (rslot, rextra, rbits) = encode_length_slot(length);
                    let (rc, rl) = rc_codes[rslot];
                    bw.write_bits(u64::from(rc), rl);
                    bw.write_bits(rextra, rbits);
                }
                Token::Match {
                    length_slot,
                    len_extra_val,
                    len_extra_bits,
                    dist_code,
                    dist_high_val,
                    dist_high_bits,
                    dist_low_sym,
                } => {
                    let (c, l) = nc_codes[262 + length_slot];
                    bw.write_bits(u64::from(c), l);
                    bw.write_bits(len_extra_val, len_extra_bits);

                    let (dc, dl) = dc_codes[dist_code];
                    bw.write_bits(u64::from(dc), dl);
                    bw.write_bits(dist_high_val, dist_high_bits);
                    if let Some(low) = dist_low_sym {
                        let (lc, ll) = ldc_codes[low as usize];
                        bw.write_bits(u64::from(lc), ll);
                    }
                }
            }
        }

        let (payload, extra_bits) = bw.finish();
        let block_bytes = payload.len();
        let num_size_bytes = if block_bytes <= 0xFF {
            1
        } else if block_bytes <= 0xFFFF {
            2
        } else {
            3
        };

        let mut flags: u8 = 0x80;
        if is_last {
            flags |= 0x40;
        }
        flags |= ((num_size_bytes - 1) as u8) << 3;
        let bit_size = if extra_bits == 0 { 0 } else { extra_bits - 1 };
        flags |= bit_size & 0x07;

        let mut checksum = 0x5Au8 ^ flags;
        let mut size_bytes = Vec::with_capacity(num_size_bytes);
        for i in 0..num_size_bytes {
            let b = ((block_bytes >> (i * 8)) & 0xFF) as u8;
            checksum ^= b;
            size_bytes.push(b);
        }

        let mut block = Vec::with_capacity(2 + num_size_bytes + payload.len());
        block.push(flags);
        block.push(checksum);
        block.extend_from_slice(&size_bytes);
        block.extend_from_slice(&payload);
        block
    }

    fn write_tables(bw: &mut BitWriter, all_lens: &[u8]) {
        let mut rle_ops: Vec<(u8, u64, u8)> = Vec::with_capacity(all_lens.len());
        let mut bc_freq = [0u64; HUFF_BC];
        let mut i = 0usize;
        while i < all_lens.len() {
            let val = all_lens[i];
            if val == 0 {
                let mut run = 1usize;
                while i + run < all_lens.len() && all_lens[i + run] == 0 && run < 138 {
                    run += 1;
                }
                if run >= 11 {
                    rle_ops.push((19, (run - 11) as u64, 7));
                    bc_freq[19] += 1;
                    i += run;
                } else if run >= 3 {
                    rle_ops.push((18, (run - 3) as u64, 3));
                    bc_freq[18] += 1;
                    i += run;
                } else {
                    for _ in 0..run {
                        rle_ops.push((0, 0, 0));
                        bc_freq[0] += 1;
                    }
                    i += run;
                }
            } else {
                rle_ops.push((val, 0, 0));
                bc_freq[val as usize] += 1;
                i += 1;
                while i < all_lens.len() && all_lens[i] == val {
                    let mut run = 1usize;
                    while i + run < all_lens.len() && all_lens[i + run] == val && run < 138 {
                        run += 1;
                    }
                    if run >= 11 {
                        rle_ops.push((17, (run - 11) as u64, 7));
                        bc_freq[17] += 1;
                        i += run;
                    } else if run >= 3 {
                        let c = run.min(10);
                        rle_ops.push((16, (c - 3) as u64, 3));
                        bc_freq[16] += 1;
                        i += c;
                    } else {
                        break;
                    }
                }
            }
        }

        let bc_lens = compute_bit_lengths(&bc_freq, MAX_CODE_LEN);
        let bc_codes = build_canonical_codes(&bc_lens);

        for &bl in &bc_lens {
            bw.write_bits(u64::from(bl), 4);
            if bl == 15 {
                bw.write_bits(0, 4);
            }
        }

        for (sym, extra_val, extra_bits) in rle_ops {
            let (c, l) = bc_codes[sym as usize];
            bw.write_bits(u64::from(c), l);
            bw.write_bits(extra_val, extra_bits);
        }
    }

    fn tokenize_lz(&mut self, base_pos: usize, chunk_len: usize) -> Vec<Token> {
        let total_len = base_pos + chunk_len;
        let max_chain = self.method.max_chain_len();
        let use_lazy = self.method.lazy_matches();
        let mut tokens = Vec::with_capacity(chunk_len / 2);

        const HASH_BITS: usize = 16;
        const HASH_SIZE: usize = 1 << HASH_BITS;
        const NIL: u32 = u32::MAX;

        let mut head = vec![NIL; HASH_SIZE];
        let mut prev = vec![NIL; total_len];

        let hash3 = |buf: &[u8], pos: usize| -> usize {
            let h = ((buf[pos] as usize) << 10)
                ^ ((buf[pos + 1] as usize) << 5)
                ^ (buf[pos + 2] as usize);
            h & (HASH_SIZE - 1)
        };

        let seed_start = base_pos.saturating_sub(self.dict_size);
        for p in seed_start..base_pos {
            if p + 2 < total_len {
                let h = hash3(&self.history, p);
                prev[p] = head[h];
                head[h] = p as u32;
            }
        }

        let insert_pos = |pos: usize, history: &[u8], head: &mut [u32], prev: &mut [u32]| {
            if pos + 2 < total_len {
                let h = ((history[pos] as usize) << 10)
                    ^ ((history[pos + 1] as usize) << 5)
                    ^ (history[pos + 2] as usize);
                let h = h & (HASH_SIZE - 1);
                prev[pos] = head[h];
                head[h] = pos as u32;
            }
        };

        let find_best_match =
            |pos: usize, history: &[u8], head: &[u32], prev: &[u32], dict_size: usize| -> Option<(usize, usize)> {
                if pos + 3 > total_len {
                    return None;
                }
                let h = ((history[pos] as usize) << 10)
                    ^ ((history[pos + 1] as usize) << 5)
                    ^ (history[pos + 2] as usize);
                let h = h & (HASH_SIZE - 1);
                let min_pos = pos.saturating_sub(dict_size);
                let max_avail = (total_len - pos).min(MAX_SLOT_LEN);

                let mut cur = head[h];
                let mut chain = 0usize;
                let mut best_len = 0usize;
                let mut best_dist = 0usize;

                while cur != NIL && chain < max_chain {
                    let cand = cur as usize;
                    if cand < min_pos {
                        break;
                    }
                    chain += 1;
                    let dist = pos - cand;
                    if history[cand + best_len.min(max_avail - 1)]
                        == history[pos + best_len.min(max_avail - 1)]
                        && history[cand] == history[pos]
                        && history[cand + 1] == history[pos + 1]
                        && history[cand + 2] == history[pos + 2]
                    {
                        let mut len = 3usize;
                        while len < max_avail && history[cand + len] == history[pos + len] {
                            len += 1;
                        }
                        let adj = distance_length_adj(dist);
                        if len >= 2 + adj && len <= MAX_SLOT_LEN + adj && len > best_len {
                            best_len = len;
                            best_dist = dist;
                            if len == max_avail {
                                break;
                            }
                        }
                    }
                    cur = prev[cand];
                }

                if best_len >= 3 {
                    Some((best_dist, best_len))
                } else {
                    None
                }
            };

        let mut pos = base_pos;
        while pos < total_len {
            let mut rep_match: Option<(usize, usize)> = None;
            for (cidx, &cdist) in self.dist_cache.iter().enumerate() {
                if cdist <= pos && cdist <= self.dict_size && pos + 2 <= total_len {
                    let cand = pos - cdist;
                    let max_avail = (total_len - pos).min(MAX_SLOT_LEN);
                    if self.history[cand] == self.history[pos]
                        && self.history[cand + 1] == self.history[pos + 1]
                    {
                        let mut len = 2usize;
                        while len < max_avail && self.history[cand + len] == self.history[pos + len]
                        {
                            len += 1;
                        }
                        if rep_match.is_none_or(|(_, bl)| len > bl) {
                            rep_match = Some((cidx, len));
                        }
                    }
                }
            }

            let normal_match = find_best_match(pos, &self.history, &head, &prev, self.dict_size);

            if self.last_length >= 2
                && self.dist_cache[0] <= pos
                && self.dist_cache[0] <= self.dict_size
                && pos + self.last_length <= total_len
                && self.history[pos - self.dist_cache[0]..pos - self.dist_cache[0] + self.last_length]
                    == self.history[pos..pos + self.last_length]
            {
                tokens.push(Token::RepeatLast);
                for p in pos..pos + self.last_length {
                    insert_pos(p, &self.history, &mut head, &mut prev);
                }
                pos += self.last_length;
                continue;
            }

            let use_rep = match (rep_match, normal_match) {
                (Some((_, rlen)), Some((_, nlen))) => rlen + 1 >= nlen,
                (Some(_), None) => true,
                _ => false,
            };

            if use_rep {
                let (cidx, rlen) = rep_match.unwrap();
                let _dist = self.dist_cache[cidx];
                self.promote_dist(cidx);
                self.last_length = rlen;
                tokens.push(Token::RepeatDist {
                    cache_idx: cidx,
                    length: rlen,
                });
                for p in pos..pos + rlen {
                    insert_pos(p, &self.history, &mut head, &mut prev);
                }
                pos += rlen;
                continue;
            }

            if let Some((dist, len)) = normal_match {
                insert_pos(pos, &self.history, &mut head, &mut prev);
                if use_lazy && pos + 1 < total_len {
                    if let Some((_, next_len)) =
                        find_best_match(pos + 1, &self.history, &head, &prev, self.dict_size)
                    {
                        if next_len > len + 1 {
                            tokens.push(Token::Literal(self.history[pos]));
                            pos += 1;
                            continue;
                        }
                    }
                }

                let adj = distance_length_adj(dist);
                let slot_len = cmp::min(len - adj, MAX_SLOT_LEN);
                let actual_len = slot_len + adj;
                let (length_slot, len_extra_val, len_extra_bits) = encode_length_slot(slot_len);
                let (dist_code, dist_high_val, dist_high_bits, dist_low_sym) =
                    encode_distance_parts(dist);

                self.insert_dist(dist);
                self.last_length = actual_len;
                tokens.push(Token::Match {
                    length_slot,
                    len_extra_val,
                    len_extra_bits,
                    dist_code,
                    dist_high_val,
                    dist_high_bits,
                    dist_low_sym,
                });

                for p in (pos + 1)..(pos + actual_len) {
                    insert_pos(p, &self.history, &mut head, &mut prev);
                }
                pos += actual_len;
            } else {
                insert_pos(pos, &self.history, &mut head, &mut prev);
                tokens.push(Token::Literal(self.history[pos]));
                pos += 1;
            }
        }

        tokens
    }

    fn insert_dist(&mut self, dist: usize) {
        self.dist_cache[3] = self.dist_cache[2];
        self.dist_cache[2] = self.dist_cache[1];
        self.dist_cache[1] = self.dist_cache[0];
        self.dist_cache[0] = dist;
    }

    fn promote_dist(&mut self, idx: usize) {
        let dist = self.dist_cache[idx];
        for i in (1..=idx).rev() {
            self.dist_cache[i] = self.dist_cache[i - 1];
        }
        self.dist_cache[0] = dist;
    }
}
