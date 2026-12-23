---
inclusion: always
---

# OpenLink — Design System

## Design philosophy

OpenLink is a premium, local-first desktop utility for connecting Android devices with Windows computers.

Take strong inspiration from Raycast's visual craftsmanship, compact interfaces, typography, keyboard-first interactions and attention to detail.

The application must feel like professionally designed native software, not a website embedded inside a desktop window.

Establish an independent visual identity rather than directly cloning Raycast.

## Technology

- Tauri 2
- React and TypeScript
- Vite
- Hugeicons, free MIT-licensed Stroke Rounded set only (`@hugeicons/react`, `@hugeicons/core-free-icons`)
- Radix UI or equivalent accessible component primitives
- Custom components and CSS (custom properties for design tokens)
- cmdk for the command palette when it is implemented
- Motion for purposeful animations where necessary

Use installed agent skills when relevant:

- frontend-design
- vercel-react-best-practices
- vercel-composition-patterns
- web-design-guidelines

Disregard Next.js and server-side rendering recommendations because this is a native desktop application.

## Visual identity

- Premium and sophisticated appearance.
- Compact, information-efficient layouts.
- Neutral monochromatic surfaces.
- Restrained accent colors.
- Subtle borders and shadows.
- Precise spacing and alignment.
- Excellent typography.
- Consistent component states.
- Native desktop interaction patterns.

## Dark theme

Suggested initial design tokens:

| Token | Value |
|---|---|
| Window background | #111113 |
| Sidebar | #151517 |
| Elevated surface | #1C1C1F |
| Hover surface | #252528 |
| Active surface | #2C2C30 |
| Primary text | #F4F4F5 |
| Secondary text | #A1A1AA |
| Muted text | #71717A |
| Border | #29292D |
| Accent | #6D9AFF |
| Success | #4ADE80 |
| Warning | #FBBF24 |
| Destructive | #F87171 |

## Light theme

| Token | Value |
|---|---|
| Window background | #F8F8FA |
| Sidebar | #F0F0F2 |
| Elevated surface | #FFFFFF |
| Hover surface | #EBEBEF |
| Active surface | #E2E2E7 |
| Primary text | #18181B |
| Secondary text | #52525B |
| Muted text | #71717A |
| Border | #DCDCE1 |
| Accent | #2563EB |
| Success | #15803D |
| Warning | #B45309 |
| Destructive | #DC2626 |

These tokens are starting points. Refine them through actual visual testing and accessibility checks.

Support dark, light and system theme preferences. Persist the selected theme locally.

## Typography

- Prefer Geist, Inter or a suitable native system font.
- Bundle fonts locally and respect font licenses.
- Standard interface text: 13–14px.
- Secondary information: 11–12px.
- Section headings: 14–16px.
- Page headings: 20–24px.
- Use appropriate font weights rather than excessive bold text.
- Use tabular numerals for battery percentages, transfer speeds and numerical information.

## Layout

- Compact navigation sidebar.
- Structured lists and grouped settings.
- Split-pane layouts where appropriate.
- Consistent 4px-based spacing system.
- Restrained border radii, generally 6–10px.
- Responsive desktop window layouts.
- High-DPI display support.
- Proper native window behavior.

Prefer structured information over unnecessarily large cards.

## Components

Create a consistent reusable component library covering:

- Buttons
- Icon buttons
- Dropdown menus
- Context menus
- Command palette
- Search inputs
- Toggle switches
- Select menus
- Dialogs
- Tooltips
- Segmented controls
- Tabs
- Device list items
- Notification rows
- File transfer indicators
- Toast notifications
- Empty states
- Loading states
- Error states

Every component must have appropriate hover, active, focus, disabled and loading states.

Use Hugeicons exclusively, and only the free MIT-licensed collection. Do not use Hugeicons Pro or any other proprietary icon assets, Lucide, or other icon libraries.

Do not use React Bits or other source-available component collections (`docs/DECISIONS.md` D-15). Build enhanced interactions with Motion, Radix UI and CSS.

## Keyboard-first interactions

Implement appropriate shortcuts:

- Ctrl+K: Command palette
- Ctrl+F: Search current view
- Escape: Dismiss menus and dialogs
- Arrow keys: Navigate lists
- Enter: Confirm selected actions

Display shortcut hints where appropriate.

Do not interfere with native operating system shortcuts.

The command palette should eventually support switching devices, accessing settings, sending files and executing other implemented actions. Build it on cmdk inside a Radix Dialog.

## Animations

- Prefer subtle transitions between 100–200ms.
- Animate menus, dialogs, popovers and meaningful state changes.
- Avoid excessive spring effects.
- Respect reduced-motion preferences.
- Prioritize responsiveness.
- Do not introduce decorative animations merely to make the interface look advanced.

## Application structure

Potential navigation destinations:

- Overview
- Devices
- Notifications
- Files
- Clipboard
- Screen
- Settings

Only expose features that have actually been implemented.

Do not create non-functional pages or placeholder navigation items.

When no device is connected, provide a polished and useful pairing experience instead of fake device information.

## Prohibited design patterns

Never use:

- Generic AI-generated dashboard aesthetics
- Purple-blue gradients
- Glowing decorative borders
- Excessive glassmorphism
- Unnecessary bento grids
- Oversized cards
- Excessive whitespace
- Excessively rounded components
- Emoji as interface icons
- Fake statistics
- Fake connected devices
- Fake notifications
- Placeholder user profiles
- Non-functional buttons
- Meaningless status badges
- Marketing language inside the application
- Unnecessary illustrations
- Runtime dependencies on external font or asset CDNs

OpenLink is a practical desktop utility, not a SaaS landing page.

## Android companion design

The Android application should share OpenLink's visual identity while respecting native Android interaction patterns.

Use Kotlin, Jetpack Compose and customized Material 3 foundations.

Keep the companion application lightweight and straightforward.

Prioritize device discovery, pairing, connection status and permission management.

Do not simply reproduce the desktop layout on a mobile screen.

## Accessibility

Support:

- Keyboard navigation
- Visible focus indicators
- Accessible component labels
- Screen readers
- Appropriate color contrast
- Text scaling
- High-DPI displays
- Reduced motion

Accessibility is part of the design system, not an optional improvement.

## Visual quality assurance

Before considering a screen complete:

1. Render the actual implemented interface.
2. Capture and inspect screenshots where possible.
3. Review typography, spacing and alignment.
4. Test both dark and light themes.
5. Test multiple window sizes.
6. Verify keyboard navigation.
7. Verify component interaction states.
8. Confirm every exposed control is functional.
9. Review the interface for generic AI-generated design patterns.
10. Refine the implementation based on actual visual results.

Use installed design and frontend skills during implementation and review.

Never claim that visual testing was performed unless the interface was actually rendered and inspected.

## Final standard

OpenLink should feel like a carefully engineered, exceptionally polished desktop utility that users would genuinely prefer over Microsoft Phone Link.

The quality bar is comparable to Raycast, not a generic React dashboard.
