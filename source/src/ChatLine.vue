<script setup lang="ts">
import { Bot } from 'pulsoicon-vue/icons/bot'
import ChatNotice, { type Notice } from './ChatNotice.vue'
import ChatRedemption, { type Reward } from './ChatRedemption.vue'
import ChatBadge from './ChatBadge.vue'
import { t } from './i18n'
import { chatAuthor } from './chatAuthor'
import { computed } from 'vue'
import { offer } from './contextMenu'
import ChatSource from './ChatSource.vue'
import type { Source } from './chatSources'
import ChatBody from './ChatBody.vue'
import ChatClip from './ChatClip.vue'
import { firstClip } from './chatLinks'
import DeletedBody from './DeletedBody.vue'

import type { Cheer, CheerToken } from './cheermotes'

type MentionProfile = Pick<Line, 'user' | 'author' | 'author_login'>
export interface Media { cheer?: Cheer; cheermote?: CheerToken; text: string; mention?: boolean; profile?: MentionProfile; mention_user?: MentionProfile; href?: string; image?: string; fallback?: string; parse_codes?: boolean }
interface Reply {
  parent_message_id: string
  parent_user_id: string
  parent_user_name: string
  parent_user_login: string
  parent_message_body: string
  thread_message_id: string
  thread_user_id: string
  thread_user_name: string
  thread_user_login: string
}
export interface Line {
  automatic?:string
  deleted?: boolean
  notice?: Notice
  reward_id?: string
  source?: Source
  subscription?: { badge: string; tier?: number; months?: number }
  reply?: Reply
  protected?: boolean
  unverified_source?: boolean
  timestamp?: string
  received_only?: boolean
  id: string
  user: string
  author: string
  author_login?: string
  text: string
  bits?: number
  color: string
  badges: string[]
  fragments?: Media[]
  action?: boolean
  highlighted?: boolean
}
const props = defineProps<{ login: string; clipActor?: string; timestamps?: boolean; rewards?: Record<string, Reward>; pointsIcon?: string; line: Line; badges?: Record<string, string>; parts: Media[]; nickname: string; openable?: boolean; ownMentionNames?: string[]; actor?: string }>()
const emit = defineEmits<{ conversation: []; profile: [user: string, author: string, login: string | undefined, event: MouseEvent]; enlarge: [part: Media] }>()
const mentioned = computed(() => !props.line.deleted && props.parts.some(part =>
  part.mention && (part.mention_user
    ? part.mention_user.user === props.actor
    : props.ownMentionNames?.includes(part.text.slice(1).toLowerCase()))
))
const clip = computed(() => props.clipActor && !props.line.deleted && !props.line.notice?.anonymous ? firstClip(props.line.text) : undefined)
const author = computed(() => chatAuthor(props.line.author, props.line.author_login))
const instant = computed(() => {
  const date = new Date(props.line.timestamp ?? '')
  return props.timestamps && Number.isFinite(date.getTime()) ? date : undefined
})
const formatter = new Intl.DateTimeFormat('en-GB', { hour:'2-digit', minute:'2-digit', second:'2-digit', hourCycle:'h23' })
</script>

<template>
  <ChatNotice v-if="line.notice" :login="login" :clip-actor="clipActor" :notice="line.notice" :line="line" :badges="badges" :nickname="nickname" :parts="parts" :points-icon="pointsIcon">
    <time v-if="timestamps" :datetime="instant ? line.timestamp : undefined">{{ instant ? formatter.format(instant) : '--:--:--' }}</time>
    <template #tail><ChatClip v-if="clip && clipActor" v-bind="clip" :actor="clipActor" :login="login"/></template>
  </ChatNotice>
  <div v-else :style="line.action ? {fontStyle:'italic',color:nickname} : {}" :class="{ 'chat-automatic': line.automatic, 'chat-highlighted': line.highlighted, 'chat-mentions-you': mentioned }">
    <ChatRedemption v-if="!line.deleted && line.reward_id && rewards?.[line.reward_id]?.title" class="chat-redemption-header" :reward="rewards[line.reward_id]" :icon="pointsIcon"/>
    <slot />
    <div class="chat-message">
      <div class="chat-message-text">
        <time v-if="timestamps" :datetime="instant ? line.timestamp : undefined">{{ instant ? formatter.format(instant) : '--:--:--' }}</time>
        <ChatSource v-if="line.source" :source="line.source" />
        <span v-if="line.automatic" class="automatic" role="img" :title="t('Sent automatically by {plugin}', {plugin:line.automatic})" :aria-label="t('Sent automatically by {plugin}', {plugin:line.automatic})"><Bot :size="15" aria-hidden="true"/></span>
        <template v-for="badge in line.badges" :key="badge">
          <ChatBadge :badge="badge" :image="badges?.[badge]" :subscription="line.subscription" :fallback="!openable"/>
        </template>
        <button v-if="openable && line.user" class="chat-author" type="button" :style="{ color: nickname }"
          @contextmenu="offer($event,'Open message history',() => $emit('conversation'))"
          @click="$emit('profile', line.user, line.author, line.author_login, $event)">{{ author }}</button>
        <strong v-else :style="{ color: nickname }">{{ author }}</strong><span aria-hidden="true">{{ line.action ? ' ' : ': ' }}</span><span v-if="line.highlighted" class="visually-hidden">{{ t('Highlighted message') }}</span>
        <span v-if="mentioned" class="visually-hidden">{{ t('Mentions you') }}</span>
        <DeletedBody v-if="line.deleted" :text="line.text"/>
        <ChatBody v-else :parts="parts" :login="login" :clip-actor="clipActor" :openable="openable" @enlarge="$emit('enlarge', $event)"
          @profile="(profile, event) => emit('profile', profile.user, profile.author, profile.author_login, event)"/>
      </div>
      <slot name="actions"/>
    </div>
    <ChatClip v-if="clip && clipActor" v-bind="clip" :actor="clipActor" :login="login"/>
    <slot name="tail"/>
  </div>
</template>

<style scoped>
.automatic { display:inline-flex; vertical-align:middle; color:var(--accent); margin-right:4px; }
</style>
