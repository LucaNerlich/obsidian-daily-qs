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

  // Typography roles
  readonly property int fontTitle: Style.font.title
  readonly property int fontBody: Style.font.body
  readonly property int fontCaption: Style.font.caption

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
  readonly property real hitSlop: space4
  readonly property real emptyStatePaddingY: space24
  readonly property real barPaddingX: space16
  // WidgetButton applies Style.spaceReal() to these two, so keep raw base values.
  readonly property real barMarginX: 8
  readonly property real barPaddingY: 4

  // Control and icon roles
  // PanelActionButton keeps odd sizes so odd-width glyphs center symmetrically;
  // TextButton shares the height so buttons in one row align.
  readonly property real actionButtonSize: Math.floor(space24) | 1
  readonly property real controlSize: actionButtonSize
  readonly property real checkboxSize: space16
  readonly property real barIconSize: space12
  readonly property real heroIconSize: space24
  readonly property real indicatorDotSize: space4
  readonly property real dayCellHeight: space48
  readonly property real dayDotSize: space8

  // Surface roles
  readonly property real hairline: Math.max(1, Style.normalBorderWidth)
  readonly property real controlRadius: Math.max(2, Style.cornerRadius * 0.45)
  readonly property real surfaceRadius: Style.cornerRadius
  readonly property real panelMaxWidth: Style.space(400)
  readonly property real panelMaxHeight: Style.space(576)
  readonly property real menuWidth: Style.space(192)
  readonly property real menuInset: space4
  readonly property real menuRowHeight: space32
  readonly property real menuRowGap: space4
  readonly property real mutedOpacity: 0.45
  readonly property real disabledOpacity: 0.4
}
