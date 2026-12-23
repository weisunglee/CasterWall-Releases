<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'

defineProps<{ label: string }>()
const viewport = ref<HTMLElement>()
const text = ref<HTMLElement>()
let animation: Animation | undefined

function scrollCategory() {
  animation?.cancel()
  const track = text.value!
  const style = getComputedStyle(track)
  if (style.display === 'inline') return
  const distance = parseFloat(style.width) - parseFloat(getComputedStyle(viewport.value!).width)
  if (distance <= 0) return

  const duration = distance / 22 + 2
  const start = 'translateX(0)'
  const end = `translateX(-${distance}px)`
  animation = track.animate([
    { transform: start },
    { transform: start, offset: 0.6 / duration },
    { transform: end, offset: 1 - 1.4 / duration },
    { transform: end }
  ], { duration: duration * 1000, iterations: Infinity })
}

const observer = new ResizeObserver(scrollCategory)
onMounted(() => {
  observer.observe(viewport.value!)
  observer.observe(text.value!)
})
onBeforeUnmount(() => {
  observer.disconnect()
  animation?.cancel()
})
</script>

<template>
  <span ref="viewport" class="category" :title="label"><span ref="text">{{ label }}</span></span>
</template>

<style>
@media (prefers-reduced-motion: no-preference) {
  .channel-row:is(:hover, :focus-visible) .category > span { display: block; width: max-content; }
}
</style>
