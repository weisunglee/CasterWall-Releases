import { ref } from 'vue'
import zhTW from '../locales/zh-TW.json'
import { locales, type Locale } from './languages'
export { locales, type Locale }
export const catalogs: Partial<Record<Locale, Record<string, string>>> = { 'zh-TW': zhTW }

const root = typeof document === 'undefined' ? undefined : document.documentElement
export const locale = ref<Locale>(locales.find(item => item.html === root?.lang)?.tag ?? 'en')

export function t(text: string, values?: Record<string, unknown>) {
  const found = catalogs[locale.value]?.[text] ?? text
  return values ? found.replace(/\{(\w+)\}/g, (field, name) => name in values ? String(values[name]) : field) : found
}

export function msg(text: string) {
  return text
}

export function setLocale(next: Locale) {
  window.casterAccount?.(`locale-${next}`)
}

if (typeof window !== 'undefined') window.addEventListener('cw-locale', event => {
  if ((event as CustomEvent<string>).detail !== locale.value) location.reload()
})
