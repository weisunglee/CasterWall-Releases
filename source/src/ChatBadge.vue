<script setup lang="ts">
import { computed, ref } from 'vue'
import { t } from './i18n'
import type { Line } from './ChatLine.vue'

export interface BadgeRecord { keys: string[]; image_ids?: (string|null)[]; subscription?: Line['subscription'] }
const props = defineProps<{ badge: string; image?: string; subscription?: Line['subscription']; own?: boolean; fallback?: boolean }>()
const tip = ref<{left:string;top:string}>()
const failed = ref('')
const label = computed(() => {
  const months = props.subscription?.badge === props.badge ? props.subscription.months : undefined
  const duration = months && Number.isSafeInteger(months) && months > 0
    ? months === 1 ? t('Subscribed for 1 month') : t('Subscribed for {months} months', { months }) : ''
  const [name, version] = props.badge.split('/')
  switch (name) {
    case 'subscriber': return duration || t('Subscriber')
    case 'founder': return duration ? t('Founder · {duration}', {duration}) : t('Founder')
    case 'moderator': return t('Moderator')
    case 'lead_moderator': return t('Lead moderator')
    case 'broadcaster': return t('Broadcaster')
    case 'vip': return t('VIP')
    case 'partner': return t('Verified partner')
    case 'staff': return t('Twitch staff')
    case 'premium': return t('Prime Gaming')
    case 'turbo': return t('Twitch Turbo')
    case 'sub-gifter': {
      const count = /^[0-9]+$/.test(version ?? '') ? Number(version) : NaN
      if (!Number.isSafeInteger(count)) return t('Subscription gifter')
      return count === 1 ? t('1 gift sub') : t('{count} gift subs', {count})
    }
    case 'bits': return t('Cheerer')
    case 'artist-badge': return t('Artist')
    default: return t('Chat badge')
  }
})
function show(event: MouseEvent) {
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect()
  tip.value = {left: Math.max(4,Math.min(rect.left,innerWidth - 238))+'px',top:(rect.top > 44 ? rect.top-36 : rect.bottom+4)+'px'}
}
</script>

<template>
  <img v-if="image && failed !== image" :key="image" :class="own ? 'own-badge' : 'chat-badge'" :src="image"
    :alt="label" :aria-label="label" :width="own ? 18 : 16" :height="own ? 18 : 16" referrerpolicy="no-referrer"
    @mouseenter="show" @mouseleave="tip=undefined" @error="failed=image;tip=undefined">
  <span v-else-if="fallback" class="badge-text" role="img" :aria-label="label" @mouseenter="show" @mouseleave="tip=undefined">{{ label }}</span>
  <Teleport v-if="tip" to="body"><span class="badge-tip" :style="tip" aria-hidden="true">{{ label }}</span></Teleport>
</template>

<style scoped>
.badge-text { display:inline; margin-inline-end:4px; border-radius:4px; padding:1px 4px; background:var(--badge-label-surface); color:var(--badge-label-text); font-size:11px; line-height:1.4; }
.badge-tip { position:fixed; z-index:10000; pointer-events:none; max-width:min(230px,95vw); overflow-wrap:anywhere; background:var(--tooltip-surface); border:1px solid var(--tooltip-border); color: var(--tooltip-text); font-size:13px; line-height:1.4; padding:4px 8px; border-radius:5px; box-shadow:0 2px 8px var(--shadow-medium); }
</style>
