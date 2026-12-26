<script setup lang="ts">
import { Lock } from 'pulsoicon-vue/icons/lock'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'

const props = defineProps<{ locked:boolean; name: string; details: string; mark?: string; title?: string; avatar?: string; obscured: boolean; prioritizeName?: boolean }>()
const label = computed(() => props.title ? `${props.name} · ${props.title}` : props.name)
const heading = ref<HTMLElement>()
const viewport = ref<HTMLElement>()
const text = ref<HTMLElement>()
const tip = ref<HTMLElement>()
const distance = ref(0)
let observer: ResizeObserver

function measure() {
  const width = parseFloat(getComputedStyle(viewport.value!).width)
  const style = getComputedStyle(text.value!)
  const length = parseFloat(style.width)
  distance.value = style.visibility === 'visible' && length > width ? length + 32 : 0
  if (tip.value?.showPopover && tip.value.matches(':popover-open')) show()
}

function show() {
  const panel = tip.value!
  if (!panel.showPopover) return
  const anchor = heading.value!.getBoundingClientRect()
  if (!panel.matches(':popover-open')) panel.showPopover()
  const { width, height } = panel.getBoundingClientRect()
  panel.style.left = `${Math.max(0, Math.min(anchor.left, innerWidth - width))}px`
  panel.style.top = `${anchor.bottom + height <= innerHeight ? anchor.bottom : Math.max(0, anchor.top - height)}px`
}

function dismiss() {
  if (!heading.value?.matches(':hover, :focus')) tip.value?.hidePopover?.()
}

watch(label, () => {
  measure()
  if (distance.value) text.value?.parentElement?.getAnimations().forEach(animation => animation.currentTime = 0)
}, {flush: 'post'})
onMounted(() => {
  observer = new ResizeObserver(measure)
  observer.observe(viewport.value!)
  observer.observe(text.value!)
})
onBeforeUnmount(() => observer.disconnect())
</script>

<template>
  <h2 ref="heading" :class="{'priority-identity': prioritizeName}" tabindex="0" :aria-label="label" :aria-description="details || undefined" @mouseenter="show" @mouseleave="dismiss"
    @focus="show" @blur="dismiss" @keydown.esc="tip?.hidePopover?.()">
    <span class="avatar tile-avatar" :class="mark" aria-hidden="true">{{ name.slice(0, 1) }}<img v-if="avatar" :key="avatar" :src="avatar" alt="" referrerpolicy="no-referrer" @error="($event.target as HTMLImageElement).hidden = true"></span>
    <Lock v-if="locked" class="channel-lock" :size="13" aria-hidden="true"/>
    <span class="identity-size" :data-name="prioritizeName ? name : undefined">
      <span ref="viewport" class="identity-window" aria-hidden="true">
        <span class="identity-track" :class="{ scrolling: distance && !obscured }" :style="{ animationDuration: distance / 24 + 's' }">
          <span ref="text">{{ name }}<span v-if="title"> · {{ title }}</span></span>
          <span v-if="distance && !obscured">{{ name }}<span v-if="title"> · {{ title }}</span></span>
        </span>
      </span>
    </span>
  </h2>
  <span ref="tip" class="identity-tip" popover="manual" aria-hidden="true">{{ label }}</span>
</template>

<style>
.tile-heading h2 { display: flex; align-items: center; gap: inherit; min-width: 18px; flex: 1; }
.identity-size { display: contents; }
.tile-heading h2.priority-identity { flex: 0 1 auto; }
.priority-identity .identity-size { display: grid; grid-template-columns: minmax(0, 1fr); min-width: 0; }
.priority-identity .identity-size::before { content: attr(data-name); visibility: hidden; white-space: nowrap; min-width: 84px; grid-area: 1 / 1; }
.priority-identity .identity-window { grid-area: 1 / 1; }
.identity-window { min-width: 0; flex: 1; overflow: hidden; container-type: inline-size; }
.identity-track { display: flex; width: max-content; gap: 32px; white-space: nowrap; }
.identity-track > span > span { font-weight: 400; color: var(--muted); }
@supports not selector(:popover-open) { .identity-tip { display: none; } }
.identity-tip {
  position: fixed; inset: auto; margin: 0; max-width: min(440px, 100vw); padding: 6px 10px;
  background: var(--background); color: inherit; border: 1px solid var(--border); border-radius: 6px;
  overflow-wrap: anywhere; font-size: 13px; line-height: 1.5; pointer-events: none;
}
@container (width < 84px) {
  .identity-track { visibility: hidden; }
}
@media (prefers-reduced-motion: no-preference) {
  .identity-track.scrolling { animation: tile-scroll linear infinite; }
  .tile-heading h2:is(:hover, :focus-visible) .identity-track { animation-play-state: paused; }
}
@keyframes tile-scroll {
  to { transform: translateX(calc(-50% - 16px)); }
}
</style>
