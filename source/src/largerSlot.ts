import { restoreLargerSlot } from './wall'

const grids = new Map<number, {columns: number; rows: number; wide: number; tall: number}>([
  [2, {columns: 3, rows: 1, wide: 2, tall: 1}],
  [3, {columns: 3, rows: 2, wide: 2, tall: 2}],
  [4, {columns: 3, rows: 3, wide: 2, tall: 3}],
  [6, {columns: 3, rows: 3, wide: 2, tall: 2}],
  [8, {columns: 4, rows: 3, wide: 2, tall: 2}],
  [9, {columns: 4, rows: 3, wide: 2, tall: 2}],
  [12, {columns: 5, rows: 3, wide: 2, tall: 2}],
  [16, {columns: 5, rows: 4, wide: 2, tall: 2}],
  [25, {columns: 6, rows: 5, wide: 3, tall: 2}],
  [36, {columns: 7, rows: 6, wide: 3, tall: 2}],
])

export function largerSlotLayout(count: number, larger: number) {
  const grid = grids.get(count)
  if (!grid || restoreLargerSlot(count, larger) === undefined) return
  const { columns, rows, wide, tall } = grid
  const areas = new Map([[larger, `1 / 1 / span ${tall} / span ${wide}`]])
  let slot = 1
  for (let row = 1; row <= rows; row++) {
    for (let column = 1; column <= columns; column++) {
      if (row <= tall && column <= wide) continue
      if (slot === larger) slot++
      if (slot > count) break
      areas.set(slot++, `${row} / ${column} / span 1 / span 1`)
    }
  }
  return { columns, rows, areas }
}
