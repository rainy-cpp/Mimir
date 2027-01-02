/** 轻量 hash 路由（不引入 vue-router）。路由元信息同时驱动侧栏、移动底栏与设置页签。 */

import type { Component } from 'vue'
import {
  AudioLines,
  Bot,
  BookMarked,
  BookOpenCheck,
  CalendarCheck2,
  ClipboardCheck,
  Cloud,
  GitFork,
  HardDriveDownload,
  Headphones,
  Library,
  Mic,
  PenLine,
  Settings,
  Terminal,
} from 'lucide-vue-next'

export const ROUTE_NAMES = [
  'books',
  'mock',
  'listening',
  'plan',
  'writing',
  'syntax',
  'speaking',
  'vocab',
  'ai-cli',
  'review',
  'settings',
  'voices',
  'sync',
  'ai-settings',
  'speaking-settings',
] as const

export type RouteName = (typeof ROUTE_NAMES)[number]

export interface RouteMeta {
  name: RouteName
  hash: string
  label: string
  english: string
  description: string
  icon: Component
}

/** 全部路由元信息（含仅通过 URL 访问的 review）。 */
export const ROUTES: RouteMeta[] = [
  {
    name: 'books',
    hash: '#/books',
    label: '题库',
    english: 'Question Bank',
    description: '管理真题书本与题目',
    icon: Library,
  },
  {
    name: 'mock',
    hash: '#/mock',
    label: '模考',
    english: 'Mock Exam',
    description: '模拟考试',
    icon: ClipboardCheck,
  },
  {
    name: 'listening',
    hash: '#/listening',
    label: '精听',
    english: 'Listening Studio',
    description: '逐句听写练习',
    icon: Headphones,
  },
  {
    name: 'plan',
    hash: '#/plan',
    label: '学习计划',
    english: 'Study Plan',
    description: '学习计划与复习',
    icon: CalendarCheck2,
  },
  {
    name: 'writing',
    hash: '#/writing',
    label: '写作',
    english: 'Writing Lab',
    description: '单句练习与作文训练',
    icon: PenLine,
  },
  {
    name: 'syntax',
    hash: '#/syntax',
    label: '句式分析',
    english: 'Syntax Breakdown',
    description: '拆开看长难句主谓宾与从句',
    icon: GitFork,
  },
  {
    name: 'speaking',
    hash: '#/speaking',
    label: '口语',
    english: 'Speaking Lab',
    description: '口语对话与读音检查',
    icon: Mic,
  },
  {
    name: 'vocab',
    hash: '#/vocab',
    label: '单词本',
    english: 'Vocabulary',
    description: '单词与短文背诵',
    icon: BookMarked,
  },
  {
    name: 'ai-cli',
    hash: '#/ai-cli',
    label: 'Copilot',
    english: 'Copilot',
    description: 'AI 对话',
    icon: Terminal,
  },
  {
    name: 'review',
    hash: '#/review',
    label: '今日复习',
    english: 'Spaced Repetition',
    description: '到期卡片复习',
    icon: BookOpenCheck,
  },
  {
    name: 'settings',
    hash: '#/settings',
    label: '设置',
    english: 'Preferences',
    description: '应用设置',
    icon: Settings,
  },
  {
    name: 'voices',
    hash: '#/voices',
    label: '音色选择',
    english: 'Voice Studio',
    description: '朗读音色管理',
    icon: AudioLines,
  },
  {
    name: 'sync',
    hash: '#/sync',
    label: '数据同步',
    english: 'WebDAV Backup',
    description: 'WebDAV 数据同步',
    icon: Cloud,
  },
  {
    name: 'ai-settings',
    hash: '#/ai-settings',
    label: 'Copilot',
    english: 'Copilot Settings',
    description: '配置 OpenAI 兼容模型',
    icon: Bot,
  },
  {
    name: 'speaking-settings',
    hash: '#/speaking-settings',
    label: '口语模型',
    english: 'Speaking Models',
    description: '管理口语离线语音模型',
    icon: HardDriveDownload,
  },
]

/** 侧栏 / 移动底栏的一级入口。 */
export const MAIN_ROUTE_NAMES = [
  'books',
  'mock',
  'listening',
  'plan',
  'writing',
  'syntax',
  'speaking',
  'vocab',
  'ai-cli',
] as const
export const SETTINGS_TAB_NAMES = [
  'settings',
  'voices',
  'sync',
  'ai-settings',
  'speaking-settings',
] as const
export type SettingsTabName = (typeof SETTINGS_TAB_NAMES)[number]

/** 侧栏一级入口：题库、模考、精听、学习计划、写作、口语、单词本、AI CLI。 */
export const MAIN_ROUTES: RouteMeta[] = ROUTES.filter((route) =>
  (MAIN_ROUTE_NAMES as readonly string[]).includes(route.name),
)

export function isSettingsRoute(route: RouteName): route is SettingsTabName {
  return (SETTINGS_TAB_NAMES as readonly string[]).includes(route)
}

/**
 * 父级导航的 active 关系：
 * - 学习计划：自身 + 今日复习（review 是 plan 的子页面）；
 * - 设置：settings / voices / sync / ai-settings / speaking-settings 五个页签；
 * - 精听 / 写作 / 口语 / 单词本 / AI CLI 及其他：仅自身。
 */
export function isRouteActive(item: RouteName, current: RouteName): boolean {
  if (item === current) return true
  if (item === 'plan') return current === 'review'
  if (item === 'settings') return isSettingsRoute(current)
  return false
}

export function routeMeta(name: RouteName): RouteMeta {
  return ROUTES.find((route) => route.name === name) ?? ROUTES[0]!
}

/**
 * 解析 hash：接受全部路由名（容忍末尾斜杠、query 与大小写）。
 * 未知 / 空 hash 返回 null，由调用方回退默认入口。
 */
export function parseHashRoute(hash: string): RouteName | null {
  const raw = (hash ?? '').replace(/^#/, '').split('?')[0].split('&')[0]
  const cleaned = raw.replace(/^\/+/, '').replace(/\/+$/, '').toLowerCase()
  if (!cleaned || cleaned.includes('/')) return null
  return (ROUTE_NAMES as readonly string[]).includes(cleaned) ? (cleaned as RouteName) : null
}

/** 首次无 hash / 未知 hash 时：<900px 移动端默认进入「学习计划」，其余进入「精听」。 */
export function defaultRouteForWidth(width: number): RouteName {
  return width < 900 ? 'plan' : 'listening'
}

export function resolveRouteFromHash(hash: string, width: number): RouteName {
  return parseHashRoute(hash) ?? defaultRouteForWidth(width)
}

export function routeToHash(route: RouteName): string {
  return `#/${route}`
}

export const ROUTE_TITLES: Record<RouteName, string> = {
  books: '题库',
  mock: '模拟考',
  listening: '精听',
  plan: '学习计划',
  writing: '写作训练',
  syntax: '句式分析',
  speaking: '口语训练',
  vocab: '单词本',
  'ai-cli': 'AI 对话',
  review: '今日复习',
  settings: '设置',
  voices: '设置 · 音色选择',
  sync: '设置 · 数据同步',
  'ai-settings': '设置 · AI 模型',
  'speaking-settings': '设置 · 口语模型',
}
