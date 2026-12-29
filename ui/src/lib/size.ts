// The size of files, in the decimal units a disk is sold in.
const UNITS = ['kB', 'MB', 'GB', 'TB']

/** `4.6 MB`, `61 MB`, `1.8 TB`; anything smaller than 1 kB counts as `1 kB`. */
export function fileSize(bytes: number): string {
  let size = Math.max(bytes, bytes > 0 ? 1000 : 0) / 1000
  let unit = 0
  while (size >= 999.5 && unit < UNITS.length - 1) {
    size /= 1000
    unit += 1
  }
  return `${size.toFixed(size < 9.95 && unit > 0 ? 1 : 0)} ${UNITS[unit]}`
}
