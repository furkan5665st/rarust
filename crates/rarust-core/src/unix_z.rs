use std::io::{self, ErrorKind};

pub fn decompress_unix_z(input: &[u8]) -> io::Result<Vec<u8>> {
    if input.len() < 3 || input[0] != 0x1F || input[1] != 0x9D {
        return Err(io::Error::new(ErrorKind::InvalidData, "Invalid .Z magic header"));
    }
    let flags = input[2];
    let max_bits = (flags & 0x1F) as usize;
    let block_mode = (flags & 0x80) != 0;
    if !(9..=16).contains(&max_bits) {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("Unsupported .Z max_bits={max_bits}"),
        ));
    }

    let max_codes = 1usize << max_bits;
    let first_free = if block_mode { 257usize } else { 256usize };
    let mut prefix = vec![0u16; max_codes];
    let mut suffix = vec![0u8; max_codes];
    for i in 0..256 {
        suffix[i] = i as u8;
    }

    let mut n_bits = 9usize;
    let mut max_code = (1usize << n_bits) - 1;
    let mut free_ent = first_free;

    let data = &input[3..];
    let mut bit_pos = 0usize;
    let total_bits = data.len() * 8;

    let read_code = |bits: usize, pos: &mut usize| -> Option<usize> {
        if *pos + bits > total_bits {
            return None;
        }
        let mut val = 0usize;
        for b in 0..bits {
            let abs = *pos + b;
            let bit = (data[abs >> 3] >> (abs & 7)) & 1;
            val |= (bit as usize) << b;
        }
        *pos += bits;
        Some(val)
    };

    let Some(first_code) = read_code(n_bits, &mut bit_pos) else {
        return Ok(Vec::new());
    };
    if first_code >= 256 {
        return Err(io::Error::new(ErrorKind::InvalidData, "Invalid initial .Z LZW code"));
    }

    let mut out = Vec::new();
    let mut old_code = first_code;
    let mut fin_char = first_code as u8;
    out.push(fin_char);

    let mut stack = Vec::with_capacity(max_codes);

    while let Some(code) = read_code(n_bits, &mut bit_pos) {
        if block_mode && code == 256 {
            free_ent = first_free;
            n_bits = 9;
            max_code = (1usize << n_bits) - 1;
            let rem = bit_pos % (n_bits * 8);
            if rem != 0 {
                let _ = rem;
            }
            let Some(next) = read_code(n_bits, &mut bit_pos) else {
                break;
            };
            if next >= 256 {
                return Err(io::Error::new(ErrorKind::InvalidData, "Invalid post-clear code"));
            }
            old_code = next;
            fin_char = next as u8;
            out.push(fin_char);
            continue;
        }

        let in_code = code;
        let mut cur = code;
        stack.clear();

        if cur >= free_ent {
            if cur > free_ent {
                return Err(io::Error::new(ErrorKind::InvalidData, "Corrupt .Z LZW stream"));
            }
            stack.push(fin_char);
            cur = old_code;
        }

        while cur >= 256 {
            stack.push(suffix[cur]);
            cur = prefix[cur] as usize;
        }
        fin_char = suffix[cur];
        stack.push(fin_char);

        while let Some(b) = stack.pop() {
            out.push(b);
        }

        if free_ent < max_codes {
            prefix[free_ent] = old_code as u16;
            suffix[free_ent] = fin_char;
            free_ent += 1;
            if free_ent > max_code && n_bits < max_bits {
                n_bits += 1;
                max_code = (1usize << n_bits) - 1;
            }
        }
        old_code = in_code;
    }

    Ok(out)
}
