import { ref } from 'vue'

export const permissionPending = ref(false)
export const needsUpgrade = ref(false)

window.addEventListener('cw-oauth', event => {
  const { missing, pending } = (event as CustomEvent<{ missing: boolean; pending: boolean }>).detail
  needsUpgrade.value = missing
  permissionPending.value = pending
})
window.addEventListener('cw-chat-permissions', () => { permissionPending.value = false })
window.addEventListener('cw-chat-logout', () => {
  needsUpgrade.value = false
  permissionPending.value = false
})

export function upgrade() {
  if (!permissionPending.value && window.casterLiveChat) {
    permissionPending.value = true
    window.casterLiveChat({ action: 'upgrade' })
  }
}
export function cancelUpgrade() {
  window.casterLiveChat?.({ action: 'cancel' })
}
