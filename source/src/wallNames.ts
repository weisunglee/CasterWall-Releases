import { shallowRef } from 'vue'
import { t } from './i18n'

declare global {
  interface Window {
    casterRenameWall?: (name: string) => void
    casterStreamWallNames?: Record<number, string>
  }
}

export const currentWallNumber = Number(new URLSearchParams(location.search).get('wall')) || 1

export const wallNames = shallowRef<Record<number, string>>(window.casterStreamWallNames ?? {})
export function wallName(number: number) {
  return wallNames.value[number] || (number === 1 ? t('Main stream wall') : t('Stream wall {a}', { a: number }))
}

window.addEventListener('cw-stream-wall-names', event => {
  wallNames.value = (event as CustomEvent<Record<number, string>>).detail
})
