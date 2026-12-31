import QtQuick
import qs.Commons

// Shared design tokens for the Obsidian Daily widget.
// Spacing uses the strict 4/8pt scale; hairlines are borders, not spacing.
QtObject {
  readonly property real space4: Style.space(4)
  readonly property real space8: Style.space(8)
  readonly property real space12: Style.space(12)
  readonly property real space16: Style.space(16)
  readonly property real space24: Style.space(24)
  readonly property real space32: Style.space(32)
  readonly property real space48: Style.space(48)

  // Spacing roles
  readonly property real inlineGap: space4
  readonly property real rowGap: space8
  readonly property real formGap: space12
  readonly property real sectionGap: space16
  readonly property real listInset: space8
  readonly property real hoverBleed: space8
  readonly property real controlPaddingX: space12
  readonly property real controlPaddingY: space4
  readonly property real indentStep: space16

  // Control and icon roles
  readonly property real controlSize: space24
  readonly property real checkboxSize: space16
  readonly property real barIconSize: space12
  readonly property real dayCellHeight: space48
  readonly property real dayDotSize: space8

  // Surface roles
  readonly property real hairline: Style.normalBorderWidth
  readonly property real checkRadius: Math.max(2, Style.cornerRadius * 0.4)
  readonly property real controlRadius: Math.max(2, Style.cornerRadius * 0.45)
  readonly property real panelMaxWidth: Style.space(400)
  readonly property real panelMaxHeight: Style.space(576)
  readonly property real menuWidth: Style.space(192)
  readonly property real mutedOpacity: 0.45
}
