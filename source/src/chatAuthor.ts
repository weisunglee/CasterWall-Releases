export function chatAuthor(author?: string, login?: string) {
  const name = author?.trim()
  const account = login?.trim()
  if (!name) return account || '—'
  if (!account || name.toLowerCase() === account.toLowerCase()) return name
  return `${name} (${account})`
}
