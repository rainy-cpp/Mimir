# Mimir Minimal Google M3 UI Design Specification

> 静态设计规范与 CSS Token 约定（零运行时依赖、零逻辑侵入、零性能负担）。

## 1. 绝对红线

- **逻辑零侵入**：不修改任何 API 请求、状态管理、数据结构、路由、事件回调、表单校验或快捷键绑定。
- **运行零负担**：
  - 严禁 `backdrop-filter: blur()`、大半径多层 `box-shadow`、`filter: drop-shadow()`、`mix-blend-mode`。
  - 严禁常驻循环装饰动画，静止时 CPU/GPU 占用趋近于 0。
  - 过渡与点击动效仅允许作用于 `transform`、`opacity`、`background-color`、`border-color`、`color`；禁止对 `width`、`height`、`top`、`left`、`margin`、`padding` 做过渡动画。
  - 不引入任何重型 UI/动效 npm 运行时依赖。

## 2. 色调层级（Tonal Elevation）

全部语义令牌统一定义在 `src/styles/tokens.css` 中，并通过 `src/styles/main.css` 映射给组件变量：

| Token                    | Light Mode               | Dark Mode                   | 用途                         |
| ------------------------ | ------------------------ | --------------------------- | ---------------------------- |
| `--ui-bg-base`           | `#ffffff`                | `#131314`                   | 主画布底色                   |
| `--ui-bg-surface`        | `#f8f9fa`                | `#1b1c1d`                   | 卡片 / 面板表面              |
| `--ui-bg-container`      | `#f0f4f9`                | `#1e1f20`                   | 侧栏 / 次级容器 / 输入容器   |
| `--ui-bg-container-high` | `#e7edf6`                | `#282a2c`                   | 浮层 / 高对比胶囊 / 弹窗页脚 |
| `--ui-border-subtle`     | `#e3e3e3`                | `#333537`                   | 1px 极细分割与边框           |
| `--ui-text-primary`      | `#1f1f1f`                | `#e3e3e3`                   | 主标题与正文                 |
| `--ui-text-secondary`    | `#5f6368`                | `#9aa0a6`                   | 次级文案与图标               |
| `--ui-accent`            | `#1a73e8`                | `#a8c7fa`                   | 主强调色                     |
| `--ui-accent-soft`       | `#d3e3fd`                | `rgba(168, 199, 250, 0.16)` | 激活态胶囊 / 轻量高亮        |
| `--ui-state-hover`       | `rgba(31, 31, 31, 0.06)` | `rgba(227, 227, 227, 0.08)` | State Layer 悬浮态           |
| `--ui-state-press`       | `rgba(31, 31, 31, 0.10)` | `rgba(227, 227, 227, 0.12)` | State Layer 按压态           |

## 3. 几何、排版与动效

- **字体栈**：`"Inter", "Google Sans", -apple-system, BlinkMacSystemFont, "Segoe UI", "Microsoft YaHei UI", sans-serif`（纯系统原生优先，零外部 WebFont 负担）。
- **圆角**：小控件 `8px`、输入框/导航项 `12px`、卡片/弹窗 `16px–24px`、主按钮/胶囊 `9999px`。
- **动效曲线**：
  - `--ui-ease-standard: cubic-bezier(0.2, 0.0, 0.0, 1.0)`
  - `--ui-ease-emphasized: cubic-bezier(0.05, 0.7, 0.1, 1.0)`
  - `--ui-duration-fast: 150ms` / `--ui-duration-normal: 240ms`
- **交互类 `.ui-interactive`**：通过 `::after` 伪元素叠加轻量状态层 + `:active { transform: scale(0.975) }` 物理阻尼按压 + `:focus-visible` 焦点环 + `prefers-reduced-motion` 完整尊重。
