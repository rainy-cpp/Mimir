/** 快捷键安全判断：绝不劫持输入框、按钮与弹窗中的键盘操作。 */

const INTERACTIVE_SELECTOR = [
  'input',
  'textarea',
  'select',
  'button',
  'a[href]',
  'summary',
  '[contenteditable="true"]',
  '[contenteditable=""]',
  '[role="button"]',
  '[role="switch"]',
  '[role="slider"]',
  '[role="radio"]',
  '[role="tab"]',
  '[role="checkbox"]',
  '[role="link"]',
  '[tabindex]:not([tabindex="-1"])',
].join(', ')

export function isInteractiveElement(target: EventTarget | null): boolean {
  if (typeof Element === 'undefined' || !(target instanceof Element)) return false
  return Boolean(target.closest(INTERACTIVE_SELECTOR))
}

export function isEditableElement(target: EventTarget | null): boolean {
  if (typeof Element === 'undefined' || !(target instanceof Element)) return false
  return Boolean(
    target.closest('input, textarea, select, [contenteditable="true"], [contenteditable=""]'),
  )
}

export function hasOpenModal(): boolean {
  if (typeof document === 'undefined') return false
  return document.querySelector('[role="dialog"][aria-modal="true"]') !== null
}

/**
 * 鼠标点击按钮后主动移开焦点：让用户能立刻按 Tab / Space 重播。
 * 键盘触发（detail === 0）时保留焦点，保证 Tab 导航不被打断。
 */
export function blurOnPointerClick(event: MouseEvent): void {
  if (event.detail > 0 && event.currentTarget instanceof HTMLElement) {
    event.currentTarget.blur()
  }
}
