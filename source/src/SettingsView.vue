<script setup lang="ts">
import ShortcutsSettings from './ShortcutsSettings.vue'
import { fixedShortcutGroups, shortcutLabels } from './shortcuts'
import { Keyboard } from 'pulsoicon-vue/icons/keyboard'
import EditAction from './EditAction.vue'
import { computed, nextTick, onMounted, onBeforeUnmount, ref, watch } from 'vue'
import { themes } from './themes'
import LanguageSelect from './LanguageSelect.vue'
import RaidSelect from './RaidSelect.vue'
import ContextMenu from './ContextMenu.vue'
import { Monitor } from 'pulsoicon-vue/icons/monitor'
import { Palette } from 'pulsoicon-vue/icons/palette'
import { Download } from 'pulsoicon-vue/icons/download'
import { Folder } from 'pulsoicon-vue/icons/folder'
import { Activity } from 'pulsoicon-vue/icons/activity'
import { BrandGithub } from 'pulsoicon-vue/icons/brand-github'
import { Star } from 'pulsoicon-vue/icons/star'
import { setStarReminder, starReminderEnabled, useStarReminder } from './starReminder'
import { Globe } from 'pulsoicon-vue/icons/globe'
import { Heart } from 'pulsoicon-vue/icons/heart'
import { Info } from 'pulsoicon-vue/icons/info'
import { Search } from 'pulsoicon-vue/icons/search'
import { CalendarClock } from 'pulsoicon-vue/icons/calendar-clock'
import { Puzzle } from 'pulsoicon-vue/icons/puzzle'
import type { Channel } from './channels'
import ArchivePanel from './ArchivePanel.vue'
import { chatPreferencesReady, preferences, savePreferences } from './chatPreferences'
import AppearanceSettings from './AppearanceSettings.vue'
import PluginManager from './PluginManager.vue'
import { playerAvailable, playerPreferences, savePlayerPreferences } from './player'
import { catalogs, locale, msg, t } from './i18n'

useStarReminder('settings')
const version = __APP_VERSION__
const followKeywords = msg('follow selected slot in chat open chat automatically click slot select slot')
const general = { title:msg('General'), icon:Monitor, keywords:msg('language followed raid auto follow ask before following do not follow refresh channels live notifications notification sound player experimental built-in player small slots official embed quality') }
const appearance = { title:msg('Appearance'), icon:Palette, keywords:msg('chat name color message color colors single color font typeface sans serif size preview show timestamps in chat') }
const shortcuts = { title:msg('Keyboard shortcuts'), icon:Keyboard, keywords:msg('keyboard shortcuts hotkeys') }
const history = { title:msg('Chat history'), icon:CalendarClock, keywords:msg('enable chat history disable clear history chat messages cache capacity MB date author keyword archive') }
const dataFolder = { title:msg('Data folder'), icon:Folder, keywords:msg('storage choose location move folder clear cache settings backup and restore export import ZIP') }
const extensions = { title:msg('Plugins'), icon:Puzzle, keywords:msg('plugin add remove enable disable permissions restart plugin log privacy cwplugin') }
const diagnostics = { title:msg('Diagnostics'), icon:Activity, keywords:msg('developer mode debug diagnostics logs export diagnostics') }
const aboutSection = { title:msg('About'), icon:Info, keywords:msg('CasterWall version check for updates software update install HannyaStudio privacy contact support@hannya.studio sponsor') }
const clearPrompt = computed(() => t('{a} {b}', {
  a: t('Delete local settings, chat history, whispers, exclusion rules and cached fonts for all accounts?'),
  b: t('This cannot be undone.'),
}))
const sections = [general, appearance, shortcuts, history, dataFolder, extensions, diagnostics, aboutSection]
const query = ref('')
const input = ref<HTMLInputElement>()
const content = ref<HTMLElement>()
const selected = ref(general.title)
const heading = ref<HTMLElement>()
const plugins = ref<InstanceType<typeof PluginManager>>()
const home = computed(() => !selected.value && !query.value)
async function focusHeading() {
  await nextTick()
  content.value?.scrollTo(0,0)
  heading.value?.focus({ preventScroll:true })
}
function showHome() {
  query.value = ''
  selected.value = ''
  focusHeading()
}
function navigate(title:string) {
  if (plugins.value?.name && title === extensions.title) return plugins.value.back()
  const fromHome = home.value
  selected.value = title
  if (fromHome) focusHeading()
}
const followGroup = ref<HTMLElement>()
const term = computed(() => query.value.toLowerCase().trim())
const matches = (...texts:string[]) => [...texts, ...texts.map(text => t(text))].join(' ').toLowerCase().includes(term.value)
const matchesFollow = computed(() => !!term.value && matches(followKeywords, msg('Chat'), msg('When a slot is selected'), msg('Play audio from this slot only'), msg('Enlarge selected slot'), msg('Switch chat to its channel'), msg('Audio follows selected slot')))
const matchesVolume = computed(() => !!term.value && matches(msg('Remember volume per:'), msg('Slot'), msg('Channel')))
const matchesTheme = computed(() => matches(msg('Color theme'), msg('Colors'), msg('System'), msg('Interface font'), msg('Window transparency'), msg('Main window transparency'), msg('opacity'), msg('Custom {a}'), ...themes.map(theme => theme.label)))
const searchChat = computed(() => !!term.value && !matchesTheme.value && matches(appearance.keywords, msg('Chat font'),msg('Message color'),msg('Single name color'),msg('Twitch name colors'),msg('Highlighted messages'),msg('Messages that mention you'),msg('Show timestamps in chat')))
const matchesShortcuts = () => {
  const labels = [shortcuts.title, shortcuts.keywords, ...Object.values(shortcutLabels), ...fixedShortcutGroups.flatMap(([title,rows]) => [title,...rows.map(([label]) => label)])]
  return matches(...labels, ...labels.map(label => catalogs['zh-TW']?.[label] ?? label))
}
const results = computed(() => sections.filter(item => matches(item.title, item.keywords)
  || (item === shortcuts && matchesShortcuts())
  || (item === appearance && (matchesTheme.value || searchChat.value))
  || (item === general && (matchesFollow.value || matchesVolume.value || matches(msg('Display language'))))))
const active = computed(() => home.value ? undefined : results.value.find(item => item.title === selected.value) ?? results.value[0])
const showFollow = computed(() => active.value === general && matchesFollow.value && !matches(general.keywords))
watch([active, showFollow], async () => {
  await nextTick()
  if (showFollow.value) followGroup.value?.scrollIntoView({block:'nearest'})
  else content.value?.scrollTo(0,0)
})
const shortcut = navigator.platform.includes('Mac') ? '⌘ F' : 'Ctrl F'
const account = ref<{ phase:string; guest?:boolean; session?:number; discovering:boolean; followed?:Pick<Channel,'broadcaster_id'|'login'|'name'|'avatar'>[] }>({phase:'starting', discovering:false})
const folder = ref({path:'',status:''})
const archiveSession = computed(() => account.value.session ?? (['loading','in','error'].includes(account.value.phase) ? 'account' : account.value.phase))
const confirming = ref(false)
const confirmingWhispers = ref(false)
const whisperClearBusy = ref(false)
const whisperClearStatus = ref('')
function clearWhispers() {
  if (!window.casterAccount || whisperClearBusy.value) return
  confirmingWhispers.value = false
  whisperClearBusy.value = true
  whisperClearStatus.value = ''
  window.casterAccount('deletewhispers')
}
const backupBusy = ref(false)
const backupStatus = ref('')
function backup(action:'exportsettings'|'importsettings') {
  if (backupBusy.value || !window.casterAccount) return
  confirming.value = false
  backupBusy.value = true
  backupStatus.value = action === 'exportsettings' ? msg('Choose where to save.') : msg('Choose a ZIP. A restore preview appears after it is verified.')
  window.casterAccount(action)
}
watch([active, () => account.value.phase, () => folder.value.path], () => { confirming.value = confirmingWhispers.value = false })
const message = ref('')
const available = ref(false)
function ready() {
  if (window.casterAbout) about()
  available.value = !!window.casterAccount
  window.casterAccount?.('sync')
  window.casterAccount?.('datafolder')
}
function keys(event: KeyboardEvent) {
  if (event.key === 'Escape' && !event.defaultPrevented && !event.isComposing && plugins.value?.name && event.target !== input.value) {
    event.preventDefault()
    plugins.value.back()
  }
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'f') {
    event.preventDefault()
    input.value?.focus()
    input.value?.select()
  }
}
function refresh() {
  window.casterAccount?.('refresh')
  message.value = msg('Channel refresh requested.')
}
declare global { interface Window { casterAbout?:boolean } }
function about() {
  window.casterAbout = false
  query.value = ''
  selected.value = msg('About')
  content.value?.scrollTo(0,0)
}
const events: Record<string,(event:Event) => void> = {
  'cw-about': about,
  'cw-ready': ready,
  'cw-app-log-result': event => { message.value = (event as CustomEvent<string>).detail },
  'cw-account': event => {
    const next = (event as CustomEvent).detail
    account.value = next.phase === 'loading' && next.session === account.value.session ? { ...next, followed:account.value.followed } : next
  },
  'cw-backup': event => {
    backupBusy.value = false
    backupStatus.value = (event as CustomEvent<string>).detail
  },
  'cw-whisper-clear': event => {
    whisperClearBusy.value = false
    whisperClearStatus.value = (event as CustomEvent<string>).detail
  },
  'cw-data-folder': event => { folder.value = (event as CustomEvent).detail },
  'cw-settings-error': () => { message.value = msg('Could not save settings.') },
}
watch(active, () => {
  message.value = ''
  plugins.value?.back(false)
})
onMounted(() => {
  window.addEventListener('keydown',keys)
  for (const [name,fn] of Object.entries(events)) window.addEventListener(name,fn)
  if (location.hash === '#about') about()
  ready()
})
onBeforeUnmount(() => {
  window.removeEventListener('keydown',keys)
  for (const [name,fn] of Object.entries(events)) window.removeEventListener(name,fn)
})
function command(action:'clearlocal'|'choosefolder'|'reviewupdate'|'openapplogs'|'exportapplogs'|'opensponsor'|'opengithubsource'|'openofficialwebsite'|'openplugincatalog') {
  message.value = ''
  window.casterAccount?.(action)
}
</script>

<template>
  <ContextMenu/>
  <main class="preferences">
    <aside>
      <label class="find"><Search :size="15" aria-hidden="true"/><input ref="input" type="search" :aria-label="t('Search settings')" :placeholder="t('Search')" v-model="query"><kbd v-if="!query">{{ shortcut }}</kbd></label>
      <nav :aria-label="t('Settings sections')">
        <button v-for="item in results" :key="item.title" :aria-current="active === item ? 'page' : undefined" @click="navigate(item.title)">
          <component :is="item.icon" :size="16" aria-hidden="true"/>{{ t(item.title) }}
        </button>
      </nav>
    </aside>
    <section ref="content" class="options">
      <div class="settings-heading" :class="{'with-actions':active === shortcuts}">
      <h1 ref="heading" tabindex="-1">
        <template v-if="home">{{ t('Settings') }}</template>
        <template v-else>
          <button @click="showHome">{{ t('Settings') }}</button>
          <span aria-hidden="true">/</span>
          <template v-if="active === extensions && plugins?.name">
            <button @click="plugins.back()">{{ t(extensions.title) }}</button>
            <span aria-hidden="true">/</span>
            <bdi aria-current="page">{{ plugins.name }}</bdi>
          </template>
          <template v-else>{{ t(active?.title ?? msg('Search results')) }}</template>
        </template>
      </h1>
      <div v-if="active === shortcuts" id="shortcut-heading-actions"></div>
      </div>
      <div v-if="home" class="settings-home">
        <button v-for="item in sections" :key="item.title" @click="navigate(item.title)">
          <component :is="item.icon" :size="18" aria-hidden="true"/>{{ t(item.title) }}
        </button>
      </div>
      <p v-else-if="!active">{{ t('No matching settings. Try other keywords.') }}</p>
      <ShortcutsSettings v-if="active === shortcuts"/>
      <div v-show="active === general">
        <h2>{{ t('Language') }}</h2>
        <div class="group">
          <div class="row language-row">{{ t('Display language') }}
            <LanguageSelect v-if="active === general" :disabled="!available"/>
          </div>
        </div>
        <h2>{{ t('Channels') }}</h2>
        <div class="group">
          <div class="row">{{ t('Followed channels') }}<button :disabled="!['in','error'].includes(account.phase) || account.discovering" @click="refresh">{{ t('Refresh channels') }}</button></div>
          <div class="row">{{ t('Raids') }}<RaidSelect/>
          </div>
          <div class="row">{{ t('Live notifications') }}<input type="checkbox" :aria-label="t('Live notifications')" :disabled="!playerAvailable" v-model="playerPreferences.live_alert" @change="savePlayerPreferences"></div>
          <div class="row">{{ t('Notification sound') }}<input type="checkbox" :aria-label="t('Notification sound')" :disabled="!playerAvailable || !playerPreferences.live_alert" v-model="playerPreferences.live_sound" @change="savePlayerPreferences"></div>
        </div>
        <h2>{{ t('Player') }}</h2>
        <div class="group">
          <div class="row">{{ t('Use the built-in player') }}<input type="checkbox" :aria-label="t('Use the built-in player')" :disabled="!playerAvailable" v-model="playerPreferences.native" @change="savePlayerPreferences"></div>
          <p>{{ t('The built-in player, experimental raid countdown and Channel Points redemption notices in chat use undocumented Twitch interfaces. Twitch can change or block them.') }}</p>
          <div class="row volume-follow">
            <span id="volume-follow">{{ t('Remember volume per:') }}</span>
            <div role="radiogroup" aria-labelledby="volume-follow">
              <label v-for="mode in ['tile','channel']" :key="mode">
                <input type="radio" name="volume-follow" :value="mode" :disabled="!playerAvailable" v-model="playerPreferences.volume_follow" @change="savePlayerPreferences">
                <span>{{ mode === 'tile' ? t('Slot') : t('Channel') }}</span>
              </label>
            </div>
          </div>
        </div>
        <h2>{{ t('When a slot is selected') }}</h2>
        <div class="group" ref="followGroup">
          <div class="row">{{ t('Play audio from this slot only') }}<input type="checkbox" :aria-label="t('Play audio from this slot only')" :disabled="!playerAvailable" v-model="playerPreferences.audio_follows_selection" @change="savePlayerPreferences"></div>
          <div class="row">{{ t('Enlarge selected slot') }}<input type="checkbox" :aria-label="t('Enlarge selected slot')" :disabled="!playerAvailable" v-model="playerPreferences.enlarge_selected_slot" @change="savePlayerPreferences"></div>
          <div class="row">{{ t('Switch chat to its channel') }}<input type="checkbox" :aria-label="t('Switch chat to its channel')" aria-describedby="follow-description" :disabled="!chatPreferencesReady" v-model="preferences.auto_open_chat" @change="savePreferences"></div>
          <small id="follow-description">{{ t('Selecting a chat tab also selects the corresponding slot if it is visible.') }}</small>
        </div>
      </div>
      <AppearanceSettings v-if="active === appearance" :query="term" :search-chat="searchChat" @navigate="focusHeading"/>
      <ArchivePanel :followed="account.followed" :scroller="content" v-if="active === history" :key="archiveSession" :phase="account.phase" :guest="account.guest === true" :folder="folder.path"/>
      <div v-show="active === dataFolder">
        <h2>{{ t('Storage location') }}</h2>
        <div class="group"><div class="row"><div class="settings-path">{{ folder.path || t('Data folder not loaded yet') }}</div><button :disabled="!folder.path || backupBusy" @click="command('choosefolder')">{{ t('Choose location') }}</button></div></div>
        <p>{{ t('Choose a parent folder to move data into a new CasterWall subfolder, or select an existing CasterWall folder to switch without moving data. After confirmation the app restarts and applies the change during startup. You can cancel before restarting.') }}</p>
        <p role="status">{{ t(folder.status) }}</p>
        <h2>{{ t('Settings backup and restore') }}</h2>
        <div class="group">
          <div class="row backup-actions">
            <button :disabled="!folder.path || backupBusy" @click="backup('exportsettings')">{{ t('Export settings ZIP') }}</button>
            <button :disabled="!folder.path || backupBusy" @click="backup('importsettings')">{{ t('Import settings ZIP') }}</button>
          </div>
          <p v-if="backupStatus" class="settings-path" role="status">{{ t(backupStatus) }}</p>
        </div>
        <h2>{{ t('Clear local data') }}</h2>
        <div class="group">
          <div class="row clear-confirm" v-if="confirming">
            <strong>{{ clearPrompt }}</strong>
            <EditAction @click="confirming = false"/>
            <button @click="confirming = false; command('clearlocal')">{{ t('Clear and close') }}</button>
          </div>
          <div class="row" v-else>
            <span>{{ t(account.phase === 'out' ? msg('Signed out of Twitch') : msg('Sign out of Twitch first')) }}</span>
            <button :disabled="account.phase !== 'out' || !folder.path || backupBusy" @click="confirming = true">{{ t('Clear local data') }}</button>
          </div>
        </div>
        <div class="group" @keydown.esc.stop="confirmingWhispers = false">
          <div class="row clear-confirm" v-if="confirmingWhispers">
            <strong>{{ t('Delete all local whispers for all accounts?') }}</strong>
            <EditAction @click="confirmingWhispers = false"/>
            <EditAction save :label="t('Confirm deletion')" @click="clearWhispers"/>
          </div>
          <div class="row" v-else>
            <button :disabled="!available || whisperClearBusy" @click="confirmingWhispers = true">{{ t('Delete all whispers') }}</button>
          </div>
          <p v-if="whisperClearStatus" role="status">{{ t(whisperClearStatus) }}</p>
        </div>
      </div>
      <div v-show="active === extensions"><PluginManager ref="plugins" :active="active === extensions" :followed="account.followed" :scroller="content" @opened="focusHeading" @browse-catalog="command('openplugincatalog')"/></div>
      <div v-show="active === diagnostics">
        <h2>{{ t('Diagnostics') }}</h2>
        <div class="group">
          <div class="row">{{ t('Diagnostic logs') }}<div class="settings-icon-actions">
            <button type="button" :aria-label="t('Open diagnostic log folder')" :title="t('Open diagnostic log folder')" @click="command('openapplogs')"><Folder :size="16" aria-hidden="true"/></button>
            <button type="button" :aria-label="t('Export diagnostic ZIP')" :title="t('Export diagnostic ZIP')" @click="command('exportapplogs')"><Download :size="16" aria-hidden="true"/></button>
          </div></div>
        </div>
        <div class="group">
          <div class="row">{{ t('Developer mode') }}<input type="checkbox" :aria-label="t('Developer mode')" :disabled="!playerAvailable" v-model="playerPreferences.debug" @change="savePlayerPreferences"></div>
        </div>
      </div>
      <div v-show="active === aboutSection">
        <h2>{{ t('About CasterWall') }}</h2>
        <div class="group">
          <div class="row"><img src="/app-icon.png" width="40" height="40" alt=""><div>CasterWall {{ version }}<p>Powered by HannyaStudio</p></div></div>
          <div class="row">{{ t('Privacy contact') }} <span>support@hannya.studio</span></div>
          <div class="row">{{ t('Software update') }}<button :disabled="!available" @click="command('reviewupdate')">{{ t('Check for updates') }}</button></div>
          <div class="row about-link-row">
            <button type="button" class="about-link" :aria-label="t('Sponsor CasterWall · Opens in the system browser')" :title="t('Sponsor CasterWall · Opens in the system browser')" @click="command('opensponsor')">
              <Heart :size="18" aria-hidden="true"/>
              <span>{{ t('Sponsor') }}</span>
            </button>
          </div>
          <div class="row about-link-row">
            <button type="button" class="about-link" :aria-label="t('GitHub source · Opens in the system browser')" :title="t('GitHub source · Opens in the system browser')" @click="command('opengithubsource')">
              <BrandGithub :size="18" aria-hidden="true"/>
              <span>GitHub</span>
            </button>
            <label v-if="starReminderEnabled !== undefined" class="about-star-reminder" :title="t('GitHub star reminder')">
              <Star :size="16" aria-hidden="true"/>
              <input type="checkbox" role="switch" :aria-label="t('GitHub star reminder')" :checked="starReminderEnabled"
                @click.prevent="setStarReminder(!starReminderEnabled)">
            </label>
          </div>
          <div class="row about-link-row">
            <button type="button" class="about-link" :aria-label="t('Official website · Opens in the system browser')" :title="t('Official website · Opens in the system browser')" @click="command('openofficialwebsite')">
              <Globe :size="18" aria-hidden="true"/>
              <span>{{ t('Official website') }}</span>
              <span class="about-link-address">casterwall.hannya.studio{{ locale === 'zh-TW' ? '' : '/en' }}</span>
            </button>
          </div>
        </div>
      </div>
      <p role="status">{{ t(message) }}</p>
    </section>
  </main>
</template>

<style>
.preferences { display:grid; grid-template-columns: 180px minmax(0,1fr); font-size:14px; line-height:1.55; accent-color:var(--accent); }
.preferences aside { background:var(--sidebar); border-right:1px solid var(--section-divider); padding:18px 10px; overflow:auto; }
.preferences .find, .preferences nav button { display:flex; gap:9px; width:100%; align-items:center; padding:8px 10px; border:0; background:transparent; border-radius:7px; }
.preferences .find { padding:6px 8px; background:var(--settings-search-surface); border:1px solid var(--settings-search-border); margin-bottom:20px; color:var(--muted); gap:5px; }
.preferences .find:focus-within { border-color:var(--accent); }
.preferences .find input { min-width:0; width:100%; font-size:13px; border:0; padding:0; outline:0; }
.preferences svg, .preferences button, .preferences input[type=checkbox] { flex:none; }
.preferences kbd { white-space:nowrap; font-family:inherit; font-size:11px; }
.preferences nav button { color:var(--settings-nav-text); margin-bottom:3px; }
.preferences button:enabled:hover { background:var(--control-hover); }
.preferences nav button[aria-current] { background:var(--settings-selected-surface); color:var(--accent); }
.preferences .options { overflow:auto; padding:20px clamp(20px,4vw,48px); }
.preferences .settings-heading.with-actions { display:flex; justify-content:space-between; align-items:start; gap:8px; }
.preferences h1 { font-size:17px; margin-bottom:26px; overflow-wrap:anywhere; outline:none; }
.preferences .options h1 button { font:inherit; color:var(--muted); background:none; padding:0; border:0; }
.preferences .options h1 button:hover { color:var(--accent); text-decoration:underline; }
.preferences .settings-home { display:grid; gap:10px; grid-template-columns:repeat(auto-fit,minmax(min(180px,100%),1fr)); }
.preferences .options .settings-home button { display:flex; align-items:center; gap:10px; padding:14px; color:inherit; font-size:14px; white-space:normal; }
.preferences .settings-home svg { color:var(--accent); }
.preferences h1 span { color:var(--settings-breadcrumb); margin:0 6px; }
.preferences h2, .preferences legend { font-size:14px; font-weight:600; color:var(--accent); margin:22px 0 8px; }
.preferences .group, .preferences fieldset { border-radius:10px; border:1px solid var(--settings-group-border); background:var(--settings-group-surface); padding:0 15px; font-size:14px; min-width:0; }
.preferences fieldset { margin-bottom:20px; padding-block:8px 14px; gap:0; }
.preferences .row, .preferences fieldset label { display:flex; align-items:center; justify-content:space-between; gap:18px; min-height:48px; padding:10px 0; font-size:14px; color:inherit; }
.preferences #follow-description { display:block; margin-bottom:12px; color:var(--muted); }
.preferences .settings-icon-actions { --settings-icon-action-gap:6px; display:grid; grid-auto-flow:column; gap:var(--settings-icon-action-gap); }
.preferences .backup-actions { justify-content:flex-start; flex-wrap:wrap; gap:8px; }
.preferences .backup-actions button { padding:5px 7px; }
.preferences .clear-confirm { flex-wrap:wrap; }
.preferences .clear-confirm strong { flex:1 1 240px; }
.preferences .row + .row, .preferences fieldset :is(.row,label) + label { border-top:1px solid var(--section-divider); }
.preferences p { color:var(--muted); font-size:13px; margin:5px 0; }
.preferences p:empty { display:none; }
.preferences .language-row { flex-wrap:wrap; row-gap:6px; }
.preferences select { flex-shrink:0; }
.preferences select, .preferences fieldset input[type=search] { max-width:60%; min-width:0; padding:4px; border:1px solid var(--border); border-radius:5px; }
.preferences .options button { font-size:13px; color:var(--accent); }
.preferences .about-link-row { padding:0; }
.preferences .options .about-link { display:flex; align-items:center; width:100%; min-height:inherit; gap:8px; padding:0; border:0; background:transparent; color:inherit; font-size:inherit; text-align:start; }
.preferences .options .about-link:hover { background:var(--control-hover); color:var(--accent); }
.preferences .about-link svg { flex:none; color:var(--accent); }
.preferences .about-link-row:has(.about-star-reminder) { gap:12px; }
.preferences .about-link-row:has(.about-star-reminder) .about-link { width:auto; }
.preferences .about-star-reminder { display:flex; align-items:center; gap:6px; min-height:32px; color:var(--muted); cursor:pointer; }
.preferences .about-star-reminder svg { fill:currentColor; stroke:currentColor; }
.preferences .about-star-reminder:has(input:checked) svg { color:var(--accent); }
.preferences .about-link-address { margin-inline-start:auto; color:var(--muted); text-align:end; overflow-wrap:anywhere; }
.preferences button:disabled, .preferences input:disabled { opacity:.5; cursor:default; }
.preferences input[type=checkbox] { appearance:none; width:34px; height:20px; border:0; border-radius:12px; padding:3px; background:var(--switch-off-surface); margin:0; cursor:pointer; }
.preferences input[type=checkbox]::before { display:block; content:''; width:14px; height:14px; border-radius:50%; background:var(--control-text); }
.preferences input[type=checkbox]:checked { background:var(--accent); }
.preferences input[type=checkbox]:checked::before { transform:translateX(14px); background:var(--switch-on-thumb); }
@media (prefers-reduced-motion: no-preference) {
  .preferences input[type=checkbox] { transition:background-color 180ms ease; }
  .preferences input[type=checkbox]::before { transition:transform 180ms ease, background-color 180ms ease; }
}
.preferences .volume-follow { white-space:nowrap; gap:6px; }
.volume-follow #volume-follow { white-space:normal; }
.volume-follow [role=radiogroup] { display:flex; flex-shrink:0; padding:3px; gap:2px; background:var(--background); border:1px solid var(--border); border-radius:9px; }
.volume-follow label { position:relative; flex:1; text-align:center; }
.volume-follow input { position:absolute; inset:0; width:100%; height:100%; margin:0; opacity:0; cursor:pointer; }
.preferences .volume-follow input:disabled { opacity:0; }
.volume-follow label span { display:block; padding:4px 12px; border-radius:6px; font-size:13px; color:var(--muted); }
.volume-follow label:hover span { background:var(--control-hover); }
.volume-follow input:checked + span { background:var(--segment-selected-surface); color:var(--accent); box-shadow:0 1px 3px var(--shadow-subtle); font-weight:600; }
.volume-follow input:focus-visible + span { outline:2px solid var(--accent); }
.volume-follow input:disabled + span { opacity:.5; }
@media (max-width:500px) {
  .preferences .volume-follow { font-size:12px; margin-inline:-10px; }
  .volume-follow label span { padding-inline:4px; font-size:12px; }
}
</style>
