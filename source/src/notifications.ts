import { computed, ref } from 'vue'
import type { SlotDragLifecycle } from './useChannelDrag'
import type { LiveChannel } from './liveAlerts'
import { zoomed } from './playback'

interface Options {
  channel?: LiveChannel
  status?: string
}

export interface Notice extends Options {
  id: number
  text: string
  time: number
  count: number
  unread: boolean
}

export type GrabNotice = (event: PointerEvent, item: Notice, lifecycle: SlotDragLifecycle) => boolean | undefined

export const layoutLockStatus = 'layoutlock'
export const pluginLayoutLockStatus = 'pluginlayoutlock'

export function onceStatus(id: string) {
  return 'once' + id.replace(/[^0-9a-z]/gi, '').slice(0,28)
}

export function useNotifications() {
  const history = ref<Notice[]>([])
  const toast = ref<Notice>()
  const heldToast = ref<Notice>()
  const shownToast = computed(() => heldToast.value ?? toast.value)
  const unread = computed(() => history.value.some(item => item.unread))
  let sequence = 0

  function remove(status: NonNullable<Options['status']>) {
    history.value = history.value.filter(item => item.status !== status)
    if (toast.value?.status === status) toast.value = undefined
  }

  function notify(text: string, { silent, ...options }: Options & { silent?: boolean } = {}) {
    if (options.status === pluginLayoutLockStatus && history.value.some(item => item.status === options.status)) return
    if (options.status?.startsWith('once') && history.value.some(item => item.status === options.status)) return
    const previous = history.value.find(item => item.text === text && item.status === options.status &&
      item.channel?.login === options.channel?.login)
    if (options.status) remove(options.status)
    const notice = { ...options, text, id: ++sequence, time: Date.now(), count: (previous?.count ?? 0) + 1, unread: true }
    history.value = [notice, ...history.value.filter(item => item !== previous).slice(0,49)]
    if (!heldToast.value && !silent && options.status !== pluginLayoutLockStatus && !zoomed.value && !document.fullscreenElement && !document.querySelector('dialog[open], #notifications')) toast.value = notice
  }

  function clearPersonal() {
    history.value = history.value.filter(item => item.status === 'update')
    toast.value = undefined
  }

  function clear() {
    history.value = []
    toast.value = undefined
  }

  function readAll() {
    for (const item of history.value) item.unread = false
  }

  return { history, toast, heldToast, shownToast, unread, notify, remove, clear, clearPersonal, readAll }
}
