import { onBeforeUnmount, onMounted, ref } from 'vue'

export function useChannelNames() {
  const names = ref(new Map<string, string>())
  const avatars = ref(new Map<string, string>())
  const wallNames = ref(window.casterWallNames)
  function receiveWallNames() { wallNames.value = window.casterWallNames }
  function hasChannelProfile(login: string) {
    return !!wallNames.value && Object.hasOwn(wallNames.value, login)
  }
  function channelAvatar(login: string) {
    return wallNames.value?.[login]?.profile_image_url || avatars.value.get(login)
  }
  function channelTitle(login: string, fallback?: string) {
    const display = (wallNames.value && Object.hasOwn(wallNames.value, login) ? wallNames.value[login].display_name : undefined) || names.value.get(login) || fallback
    if (!display) return login
    return display.toLowerCase() === login ? display : `${display}（${login}）`
  }
  onMounted(() => {
    window.addEventListener('cw-wall-names', receiveWallNames)
    receiveWallNames()
  })
  onBeforeUnmount(() => window.removeEventListener('cw-wall-names', receiveWallNames))
  return { names, avatars, channelAvatar, channelTitle, hasChannelProfile }
}
