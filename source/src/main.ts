import { createApp, watch } from 'vue'
import SettingsView from './SettingsView.vue'
import App from './App.vue'
import WallWindow from './WallWindow.vue'
import './themes.css'
import './style.css'
import { applySystemFont } from './chatPreferences'
import { playerPreferences } from './player'
import { applyTheme } from './themes'

applyTheme(playerPreferences.value.theme, playerPreferences.value.appearance)

watch(() => playerPreferences.value.appearance?.system, applySystemFont, { deep:true, immediate:true })

const wall = new URLSearchParams(location.search).has('wall')
createApp(location.search === '?settings' ? SettingsView : wall ? WallWindow : App).mount('#app')

const resetDocumentScroll = () => {
  const root = document.scrollingElement
  if (root && (root.scrollTop || root.scrollLeft)) root.scrollTo(0, 0)
}

window.addEventListener('scroll', resetDocumentScroll, { passive:true })
resetDocumentScroll()
