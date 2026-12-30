<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { frameArea, observeOverlays, placeFrameNotices } from './frameBounds'
import { zoomed } from './playback'
import { t } from './i18n'
import type { Frame } from './pluginFrames'

const props = defineProps<{frame:Frame; slot:number; muted:boolean}>()
const surface = ref<HTMLElement>()
const small = ref(false)
const guard = new AbortController()
const resize = new ResizeObserver(update)
const disconnect = observeOverlays(update)
let last = ''
function send(area:object|null) {
  const {token,session} = props.frame
  const message = {action:'show',session,token,area,slot:props.slot,muted:props.muted}
  const value = JSON.stringify(message)
  if (last === value) return
  last = value
  window.casterFrame?.(message)
}
function update(event?:Event|unknown[]) {
  if ((props.frame.autoplay || !document.hidden) && event instanceof Event && ['resize','focus','visibilitychange','cw-wall-occlusion','cw-frame-visible','pageshow'].includes(event.type)) last = ''
  const node = surface.value
  if (!node?.isConnected || (!props.frame.autoplay && (document.hidden || props.frame.covered || window.cwWallOccluded)) || document.fullscreenElement ||
    (zoomed.value && !zoomed.value.contains(node))) return send(null)
  const rect = node.getBoundingClientRect()
  const x = Math.ceil(rect.left), y = Math.ceil(rect.top)
  const width = Math.floor(rect.right) - x, height = Math.floor(rect.bottom) - y
  small.value = width < props.frame.width || height < props.frame.height
  placeFrameNotices(event)
  if (small.value || x < 0 || y < 0 || x + width > innerWidth || y + height > innerHeight) return send(null)
  send(frameArea(rect,props.frame.width,props.frame.height,event))
}
watch(() => [props.slot, props.muted, props.frame.covered, zoomed.value],update,{flush:'post'})
onMounted(() => {
  for (const name of ['resize','scroll','visibilitychange','fullscreenchange','cw-wall-occlusion','cw-frame-visible','transitionend','focus','toggle','pageshow','animationend']) {
    window.addEventListener(name,update,{capture:true,signal:guard.signal})
  }
  window.addEventListener('pagehide',()=>send(null),{signal:guard.signal})
  resize.observe(surface.value!)
  update()
})
onBeforeUnmount(() => {
  guard.abort()
  resize.disconnect()
  disconnect()
  send(null)
})
</script>
<template>
  <div ref="surface" class="frame-surface" :data-frame-width="frame.width" :data-frame-height="frame.height">
    <div v-if="small" class="empty size-warning"><div>
      <span>{{ t('Not enough space') }}</span>
      <slot/>
    </div></div>
  </div>
</template>
<style scoped>
.frame-surface { width:100%; height:100%; }
</style>
