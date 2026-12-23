import { activeTheme, chatThemeBackgrounds, paletteRevision } from './themes'

function luminance(rgb: number[]) {
  const [r,g,b] = rgb.map(byte => {
    const c = byte / 255
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

function rgb(hex: string) {
  return [1,3,5].map(start => parseInt(hex.slice(start,start+2),16))
}

const goldMinimum = (luminance(rgb('#442965')) + 0.05) * 4.5 - 0.05
let limits: { theme: string; target: number; threshold: number } | undefined

function limit() {
  const theme = activeTheme.value + paletteRevision.value
  if (limits?.theme === theme) return limits
  const light = document.documentElement.dataset.custom ? document.documentElement.dataset.custom === 'light' : ['paper', 'cloud', 'mist'].includes(activeTheme.value)
  const backgrounds = chatThemeBackgrounds().filter(value => /^#[0-9a-f]{6}$/i.test(value))
    .map(value => luminance(rgb(value)))
  const threshold = activeTheme.value === 'gold' && !document.documentElement.dataset.custom ? goldMinimum : light
    ? (Math.min(...backgrounds, 0.70) + 0.05) / 4.5 - 0.05
    : (Math.max(...backgrounds, 0.07) + 0.05) * 4.5 - 0.05
  limits = { theme, target: light ? 0 : 255, threshold }
  return limits
}

export function chatColor(value?: string | null, fallback = 'var(--accent)') {
  if (!value || !/^#[0-9a-f]{6}$/i.test(value)) return fallback
  const { target, threshold } = limit()
  const readable = (color: number[]) => target ? luminance(color) >= threshold : luminance(color) <= threshold
  const color = rgb(value)
  if (readable(color)) return value
  for (let step = 1; step <= 20; step++) {
    const adjusted = color.map(c => Math.round(c + (target-c) * step / 20))
    if (readable(adjusted)) return `rgb(${adjusted.join(',')})`
  }
  return fallback
}

export function chatPreferenceColor(value: string, defaultValue: string, token: string) {
  void paletteRevision.value
  if (activeTheme.value === 'gold' && !document.documentElement.dataset.custom) return value
  return value === defaultValue ? token : chatColor(value, token)
}
