export function noteSections(notes: string) {
  const parts = notes.trim().split(/^##[ \t]+([^\r\n]+)\r?$/m)
  const sections = new Map<string,string>()
  const duplicates = new Set<string>()
  for (let i = 1; i < parts.length; i += 2) {
    const name = parts[i].trim()
    if (sections.has(name)) duplicates.add(name)
    sections.set(name, parts[i+1].trim())
  }
  return { intro:parts[0].trim(), sections, duplicates }
}

export function localizedNotes(notes: string, language: string) {
  const { sections } = noteSections(notes)
  return sections.get(language) || sections.get('English') || notes.trim()
}
