# Task: hdlc

Write a program with `#[entry] fn main()` that decodes a stream of HDLC-like frames for up to
8 stations and reports what each frame does.

**Input:** at most 200 numbers, each a byte (below 256).

## Framing

- The byte `0x7E` (126) is a flag. A frame is the bytes between two flags. Bytes before the first
  flag are ignored.
- Inside a frame, `0x7D` (125) is an escape: it is dropped and the byte after it is XORed with
  `0x20` (so `0x7D 0x5E` stands for `0x7E` and `0x7D 0x5D` for `0x7D`). The result of unescaping
  is the frame's content.
- If an escape is directly followed by a flag, the frame has a **bad escape**. That flag still
  ends the frame (and starts the next one).
- Two flags in a row (a frame with no bytes at all) are ignored, and give no output.
- Bytes after the last flag (at least one byte, an escape included) form an incomplete frame.
  It gives no frame output. If the input has no flag, there is no incomplete frame either.

## Checking a frame

A frame's content is: address (1 byte), control (1 byte), payload (0 or more bytes), FCS
(2 bytes, high byte first). Check, in this order, and give the frame's output:

1. Bad escape: output `2`.
2. More than 32 content bytes: output `4`.
3. Fewer than 4 content bytes: output `1`.
4. The FCS must equal the CRC of the content without the FCS (address, control and payload).
   The CRC is CRC-16/CCITT-FALSE: start with `crc = 0xFFFF`; for each byte `b`,
   `crc = crc XOR (b << 8)`, then 8 times: if bit 15 of `crc` is set,
   `crc = ((crc << 1) XOR 0x1021) AND 0xFFFF`, else `crc = (crc << 1) AND 0xFFFF`.
   (The CRC of the ASCII bytes `123456789` is `0x29B1`.) If it differs, output `3`, then the
   computed CRC.
5. Address 8 or more: output `6`.
6. Otherwise the control byte `c` decides the kind of frame. Each of the 8 stations (addresses
   0–7) starts disconnected, with expected sequence number 0 and a byte count of 0.
   - **I-frame** (`c & 1 == 0`), sequence number `ns = (c >> 1) & 7`:
     - station not connected: output `7`;
     - `ns` is not the station's expected number: output `5`, then the expected number;
     - otherwise the frame is delivered: output `0`, the address, the payload length and the sum
       of the payload bytes. The expected number becomes `(ns + 1) % 8`, and the payload length
       is added to the station's byte count.
   - S- and U-frames (`c & 1 == 1`) must have an empty payload: otherwise output `8`.
   - **S-frame** (`c & 3 == 1`): station not connected: output `7`; otherwise output `0`, the
     address and the station's expected number.
   - **U-frame** (`c & 3 == 3`): let `u = c & 0xEF` (bit 4 is ignored).
     - `u == 0x2F` (connect): the station becomes connected, its expected number and byte
       count are set to 0 (also if it was connected already); output `0`, then the address.
     - `u == 0x43` (disconnect): station not connected: output `7`; otherwise output `0`, the
       address and its byte count, and the station becomes disconnected.
     - any other `u`: output `8`.

## At the end

Output the number of delivered I-frames, then `1` if there is an incomplete frame (else `0`),
then, for each connected station in address order, its address and its byte count.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples (the first: connect station 1, then an I-frame with payload `65 66`; the second:
garbage, a frame that is too short, an ignored empty frame, a frame with a wrong FCS, and an
incomplete frame):

| input | output |
|---|---|
| 126 1 63 233 130 126 1 0 65 66 164 15 126 | 0 1 0 1 2 131 1 0 1 2 |
| 9 126 1 2 3 126 126 2 16 5 6 126 7 | 1 3 26972 0 1 |
