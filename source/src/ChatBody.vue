<script setup lang="ts">
import ChatCheer from './ChatCheer.vue'
import ChatMedia from './ChatMedia.vue'
import type { Media } from './ChatLine.vue'
import { clipSlug, frameLink, openChatLink, openClipContextMenu, keepClipLinkFocus } from './chatLinks'
import { clipPreview } from './chatClips'
import { t } from './i18n'

defineProps<{ parts: Media[]; login?: string; clipActor?: string; openable?: boolean; guestLinksOnly?: boolean }>()
defineEmits<{ enlarge: [part: Media]; profile: [profile: NonNullable<Media['profile']>, event: MouseEvent] }>()

</script>

<template>
  <template v-for="(part, index) in parts" :key="index">
    <ChatCheer v-if="part.cheer" :text="part.text" :cheer="part.cheer"/>
    <button v-else-if="part.image && openable" type="button" class="chat-media-button" :aria-label="t('Enlarge {a}', { a: part.text })" @click="$emit('enlarge', part)"><ChatMedia :text="part.text" :image="part.image" :fallback="part.fallback" /></button>
    <ChatMedia v-else-if="part.image" :text="part.text" :image="part.image" :fallback="part.fallback" />
    <a v-else-if="part.href && login && (!guestLinksOnly || clipSlug(part.href) || frameLink(part.href))" class="chat-link" :href="part.href" draggable="false" @mousedown="keepClipLinkFocus($event, part.href)" @click.stop.prevent="openChatLink($event, login, part.href, clipPreview(clipActor, clipSlug(part.href)))" @auxclick.stop.prevent @contextmenu="openClipContextMenu($event, login, part.href)">{{ part.text }}</a>
    <button v-else-if="part.mention && part.profile && openable" type="button" class="chat-mention chat-mention-button" :aria-label="t('Open profile for {a}', { a: part.text })" @click="$emit('profile', part.profile, $event)">{{ part.text }}</button>
    <span v-else-if="part.mention" class="chat-mention">{{ part.text }}</span>
    <template v-else>{{ part.text }}</template>
  </template>
</template>
