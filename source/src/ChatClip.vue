<script setup lang="ts">
import { computed, shallowRef, watch } from 'vue'
import { Clapperboard } from 'pulsoicon-vue/icons/clapperboard'
import { ExternalLink } from 'pulsoicon-vue/icons/external-link'
import { Eye } from 'pulsoicon-vue/icons/eye'
import { locale, t } from './i18n'
import { watchClip } from './chatClips'
import { openChatLink, openChatLinkInBrowser, openClipContextMenu, keepClipLinkFocus } from './chatLinks'

const props = defineProps<{ actor: string; login: string; slug: string; href: string }>()
const preview = shallowRef<ReturnType<typeof watchClip>['clip']>()
watch(() => [props.actor, props.login, props.slug] as const, ([actor, login, slug], _, onCleanup) => {
  const subscription = watchClip(actor, login, slug)
  preview.value = subscription.clip
  onCleanup(subscription.release)
}, { immediate: true })
const clip = computed(() => preview.value?.value)
const playbackPreview = computed(() => clip.value && {
  title:clip.value.title, channel:clip.value.broadcaster_name, ...(clip.value.broadcaster_id ? {channelId:clip.value.broadcaster_id} : {}), duration:clip.value.duration,
})
const thumbnailFailed = shallowRef(false)
watch(() => clip.value?.thumbnail_url, () => { thumbnailFailed.value = false })
const duration = computed(() => {
  const seconds = Math.round(clip.value?.duration ?? 0)
  if (!Number.isFinite(seconds) || seconds <= 0) return ''
  const hours = Math.floor(seconds / 3600)
  const minutes = Math.floor(seconds / 60) % 60
  const remainder = String(seconds % 60).padStart(2, '0')
  return hours ? hours + ':' + String(minutes).padStart(2, '0') + ':' + remainder : minutes + ':' + remainder
})
const count = computed(() => clip.value?.view_count == null ? '' : new Intl.NumberFormat(locale.value).format(clip.value.view_count))
</script>

<template>
  <div v-if="clip" class="chat-clip-card" @mousedown.self="keepClipLinkFocus($event, href)" @click.self.stop.prevent="openChatLink($event, login, href, playbackPreview)">
    <a class="chat-clip" :href="href" draggable="false" @mousedown="keepClipLinkFocus($event, href)" @click.stop.prevent="openChatLink($event, login, href, playbackPreview)" @auxclick.stop.prevent @contextmenu="openClipContextMenu($event, login, href)">
      <span class="thumbnail" aria-hidden="true">
        <img v-if="!thumbnailFailed" :key="clip.thumbnail_url" :src="clip.thumbnail_url" alt="" loading="lazy" decoding="async" referrerpolicy="no-referrer" @error="thumbnailFailed = true">
        <Clapperboard v-else :size="20"/>
      </span>
      <span class="details">
        <strong :title="clip.title">{{ clip.title }}</strong>
        <span class="channel" :title="clip.broadcaster_name">{{ clip.broadcaster_name }}</span>
        <span v-if="duration" class="duration">{{ duration }}</span>
        <span v-else-if="count" class="views" role="img" :aria-label="t('{count} views', { count })">
          <Eye :size="13" aria-hidden="true"/>{{ count }}
        </span>
      </span>
    </a>
    <button type="button" class="clip-browser" :aria-label="t('Open in browser')" :title="t('Open in browser')" @click.stop.prevent="openChatLinkInBrowser($event, login, href)"><ExternalLink :size="16" aria-hidden="true"/></button>
  </div>
</template>

<style scoped>
.chat-clip-card { display:flex; align-items:center; gap:.65em; width:min(100%, 24em); box-sizing:border-box; margin:.35em 0; padding:.4em; border:1px solid var(--clip-border); border-radius:6px; background:var(--row-zebra); color:inherit; text-decoration:none; font-style:normal; }
.chat-clip { display:flex; align-items:center; gap:.65em; min-width:0; flex:1; color:inherit; text-decoration:none; }
.clip-browser { display:grid; place-items:center; flex:none; color:var(--muted); }
.clip-browser:is(:hover, :focus-visible) { color:var(--accent); }
.chat-clip-card:is(:hover, :focus-within) { border-color:var(--accent); }
.thumbnail { display:grid; place-items:center; color:var(--muted); flex:0 0 min(7em, 36%); aspect-ratio:16 / 9; border-radius:3px; overflow:hidden; background:var(--clip-thumbnail-surface); }
.thumbnail img { display:block; width:100%; height:100%; object-fit:cover; }
.details { display:grid; grid-template-columns:minmax(0, 1fr) auto; column-gap:.5em; flex:1; min-width:0; line-height:1.3; }
.details strong { grid-column:1 / -1; display:-webkit-box; -webkit-box-orient:vertical; -webkit-line-clamp:2; overflow:hidden; overflow-wrap:anywhere; }
.channel { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
.channel, .duration, .views { color:var(--muted); font-size:.9em; }
.views { display:inline-flex; align-items:center; gap:.2em; }
.duration, .views { font-variant-numeric:tabular-nums; }
</style>
