export function chatStripes<Key>(first = false) {
  let previous = new Map<Key, boolean>()

  return <Row>(rows: readonly Row[], keyOf: (row: Row) => Key) => {
    if (rows.length === 0) return previous

    let striped = first
    for (let index = 0; index < rows.length; index++) {
      const known = previous.get(keyOf(rows[index]))
      if (known !== undefined) {
        striped = index % 2 === 0 ? known : !known
        break
      }
    }

    const current = new Map<Key, boolean>()
    for (const row of rows) {
      const key = keyOf(row)
      striped = previous.get(key) ?? striped
      current.set(key, striped)
      striped = !striped
    }
    previous = current
    return current
  }
}
