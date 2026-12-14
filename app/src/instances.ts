/** Rows of per-tile numbers for the map's instanced drawing. It grows when a row doesn't fit, so drawing can never
 *  write past its end: sheets for files that are still being read are drawn before any file is known. */
export class Instances {
  data = new Float32Array(0);
  rows = 0;
  /** Called after the array was replaced by a bigger one: the graphics buffer must be allocated again to match. */
  onGrow: () => void = () => {};

  stride: number;

  constructor(stride: number) {
    this.stride = stride;
  }

  reset(): void {
    this.rows = 0;
  }

  /** Makes room for `rows` rows in all, keeping the ones already put. */
  reserve(rows: number): void {
    if (this.data.length >= rows * this.stride) return;
    const bigger = new Float32Array(Math.max(rows * 2, 256) * this.stride);
    bigger.set(this.data);
    this.data = bigger;
    this.onGrow();
  }

  put(values: ArrayLike<number>): void {
    this.reserve(this.rows + 1);
    this.data.set(values, this.rows++ * this.stride);
  }
}
