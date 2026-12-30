const SIZE = 33;
const BLOCKS = 2;
const BLOCK_DATA = 32;
const BLOCK_CORRECTION = 18;
const DATA_CODEWORDS = BLOCKS * BLOCK_DATA;
const BYTE_MODE = 0b0100;
const MODE_BITS = 4;
const LENGTH_BITS = 8;
const WORD_BITS = 8;
const PAD_WORDS = [0xec, 0x11] as const;
const FIELD_POLYNOMIAL = 0x11d;
const FIELD_SIZE = 256;
const LEVEL_M = 0;
const MASK = 0;
const FORMAT_POLYNOMIAL = 0x537;
const FORMAT_XOR = 0x5412;
const FORMAT_BITS = 15;
const FORMAT_CHECK_BITS = 10;
const FINDER = 7;
const TIMING = 6;
const ALIGNMENT = 26;
const ALIGNMENT_REACH = 2;
const FORMAT_LINE = 8;

export const QR_SIZE = SIZE;
export const QR_BYTES = DATA_CODEWORDS - Math.ceil((MODE_BITS + LENGTH_BITS) / WORD_BITS);

export class QrError extends Error {}

function multiply(left: number, right: number): number {
  let product = 0;
  let value = left;
  for (let bit = 0; bit < WORD_BITS; bit += 1) {
    if ((right >> bit) & 1) product ^= value;
    value <<= 1;
    if (value >= FIELD_SIZE) value ^= FIELD_POLYNOMIAL;
  }
  return product;
}

function generator(degree: number): number[] {
  let coefficients = [1];
  let root = 1;
  for (let step = 0; step < degree; step += 1) {
    const next = [...coefficients, 0];
    coefficients.forEach((value, index) => {
      next[index + 1]! ^= multiply(value, root);
    });
    coefficients = next;
    root = multiply(root, 2);
  }
  return coefficients;
}

function correction(data: readonly number[]): number[] {
  const divisor = generator(BLOCK_CORRECTION).slice(1);
  const remainder = new Array<number>(BLOCK_CORRECTION).fill(0);
  for (const word of data) {
    const factor = word ^ remainder.shift()!;
    remainder.push(0);
    divisor.forEach((value, index) => {
      remainder[index]! ^= multiply(value, factor);
    });
  }
  return remainder;
}

function dataWords(bytes: Uint8Array): number[] {
  const bits: number[] = [];
  const push = (value: number, length: number): void => {
    for (let bit = length - 1; bit >= 0; bit -= 1) bits.push((value >> bit) & 1);
  };
  push(BYTE_MODE, MODE_BITS);
  push(bytes.length, LENGTH_BITS);
  bytes.forEach((byte) => push(byte, WORD_BITS));
  push(0, Math.min(MODE_BITS, DATA_CODEWORDS * WORD_BITS - bits.length));
  push(0, (WORD_BITS - (bits.length % WORD_BITS)) % WORD_BITS);
  const words: number[] = [];
  for (let start = 0; start < bits.length; start += WORD_BITS) words.push(Number.parseInt(bits.slice(start, start + WORD_BITS).join(""), 2));
  for (let pad = 0; words.length < DATA_CODEWORDS; pad += 1) words.push(PAD_WORDS[pad % PAD_WORDS.length]!);
  return words;
}

function interleaved(words: readonly number[]): number[] {
  const blocks = Array.from({ length: BLOCKS }, (_, block) => words.slice(block * BLOCK_DATA, (block + 1) * BLOCK_DATA));
  const checks = blocks.map(correction);
  const columns = (rows: number[][], length: number): number[] => Array.from({ length }, (_, column) => rows.map((row) => row[column]!)).flat();
  return [...columns(blocks, BLOCK_DATA), ...columns(checks, BLOCK_CORRECTION)];
}

function formatBits(): number {
  const value = (LEVEL_M << 3) | MASK;
  let remainder = value << FORMAT_CHECK_BITS;
  for (let bit = FORMAT_BITS - 1; bit >= FORMAT_CHECK_BITS; bit -= 1) {
    if ((remainder >> bit) & 1) remainder ^= FORMAT_POLYNOMIAL << (bit - FORMAT_CHECK_BITS);
  }
  return ((value << FORMAT_CHECK_BITS) | remainder) ^ FORMAT_XOR;
}

export function qrMatrix(text: string): boolean[][] {
  const bytes = new TextEncoder().encode(text);
  if (bytes.length > QR_BYTES) throw new QrError("the text is too long for this code");
  const modules = Array.from({ length: SIZE }, () => new Array<boolean | undefined>(SIZE).fill(undefined));
  const set = (column: number, row: number, isDark: boolean): void => {
    if (column >= 0 && column < SIZE && row >= 0 && row < SIZE) modules[row]![column] = isDark;
  };
  const rings = (column: number, row: number, reach: number, light: readonly number[]): void => {
    for (let down = -reach; down <= reach; down += 1) {
      for (let across = -reach; across <= reach; across += 1) {
        set(column + across, row + down, !light.includes(Math.max(Math.abs(across), Math.abs(down))));
      }
    }
  };
  for (let at = 0; at < SIZE; at += 1) {
    set(at, TIMING, at % 2 === 0);
    set(TIMING, at, at % 2 === 0);
  }
  const centre = Math.floor(FINDER / 2);
  const far = SIZE - 1 - centre;
  rings(centre, centre, centre + 1, [2, 4]);
  rings(far, centre, centre + 1, [2, 4]);
  rings(centre, far, centre + 1, [2, 4]);
  rings(ALIGNMENT, ALIGNMENT, ALIGNMENT_REACH, [1]);

  const format = formatBits();
  const bit = (at: number): boolean => ((format >> at) & 1) === 1;
  for (let at = 0; at < FORMAT_BITS; at += 1) {
    if (at < TIMING) set(FORMAT_LINE, at, bit(at));
    else if (at < FORMAT_LINE) set(FORMAT_LINE, at + 1, bit(at));
    else if (at === FORMAT_LINE) set(TIMING + 1, FORMAT_LINE, bit(at));
    else set(FORMAT_BITS - 1 - at, FORMAT_LINE, bit(at));
    if (at < FORMAT_LINE) set(SIZE - 1 - at, FORMAT_LINE, bit(at));
    else set(FORMAT_LINE, SIZE - FORMAT_BITS + at, bit(at));
  }
  set(FORMAT_LINE, SIZE - FORMAT_LINE, true);

  const stream = interleaved(dataWords(bytes));
  let used = 0;
  let isUpward = true;
  for (let right = SIZE - 1; right > 0; right -= 2) {
    if (right === TIMING) right -= 1;
    for (let step = 0; step < SIZE; step += 1) {
      const row = isUpward ? SIZE - 1 - step : step;
      for (const column of [right, right - 1]) {
        if (modules[row]![column] !== undefined) continue;
        const word = stream[Math.floor(used / WORD_BITS)] ?? 0;
        const isSet = ((word >> (WORD_BITS - 1 - (used % WORD_BITS))) & 1) === 1;
        modules[row]![column] = isSet !== ((row + column) % 2 === 0);
        used += 1;
      }
    }
    isUpward = !isUpward;
  }
  return modules.map((line) => line.map((module) => module === true));
}
