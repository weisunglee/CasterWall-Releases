import names from './languageNames.json' with { type: 'json' }

export const locales = [
  { tag: 'zh-TW', name: names['zh-TW'], html: 'zh-Hant' },
  { tag: 'en', name: names.en, html: 'en' },
] as const
export type Locale = typeof locales[number]['tag']
