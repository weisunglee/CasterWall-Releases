import { msg } from './i18n'
import { shallowRef } from 'vue'

export type MenuAction = 'About' | 'Add stream' | 'Open message history'
msg('About')
msg('Add stream')
msg('Open message history')
declare global { interface Window { casterSendWall?: (wall: number, login: string) => void } }
export interface GroupChoice { id:string; name:string; joined:boolean; toggle:()=>void }
interface Menu {
  groups?: GroupChoice[]
  login?: string
  x: number
  y: number
  source: HTMLElement
  label: MenuAction
  run: () => void
}
export const menu = shallowRef<Menu>()
interface WallTarget { number: number; channels: string[]; patrol: boolean; full?: boolean }
export const walls = shallowRef<WallTarget[]>([{number:1,channels:[],patrol:false}])
window.addEventListener('cw-wall-targets', event => {
  const detail = (event as CustomEvent<WallTarget[]>).detail
  if (Array.isArray(detail)) walls.value = detail
})

export function offer(event: MouseEvent | KeyboardEvent, label: MenuAction, run: () => void, groups?:GroupChoice[], login?:string) {
  event.preventDefault()
  const source = event.target as HTMLElement
  const rect = source.getBoundingClientRect()
  const pointer = event instanceof MouseEvent && (event.clientX || event.clientY)
  menu.value = { source, label, run, groups, login, x:pointer ? event.clientX : rect.left, y:pointer ? event.clientY : rect.bottom }
}
