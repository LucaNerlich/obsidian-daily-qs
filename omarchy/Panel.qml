import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Ui
import "Model.js" as Model

// Native Quattro popup for Obsidian daily note todos (day-switchable).
Panel {
  id: root
  moduleName: "luca.obsidian-daily"
  manageIpc: false

  Tokens { id: tokens }

  property var anchorItem: null
  property var hostWidget: null
  readonly property var watcher: hostWidget
  readonly property bool hasWatcher: hostWidget !== null

  readonly property color foreground: bar ? bar.foreground : Color.foreground
  readonly property color urgent: bar ? bar.urgent : Color.urgent
  readonly property color dim: Qt.darker(foreground, 1.45)
  readonly property color accent: Color.accent
  readonly property string fontFamily: bar ? bar.fontFamily : Style.font.family

  property bool openOnly: hasWatcher ? watcher.openOnlyDefault === true : false
  // Already normalized by `BarWidget.sortOrderSetting`.
  property string sortOrder: hasWatcher ? String(watcher.sortOrderSetting || "default") : "default"
  property string searchText: ""
  property var viewState: Model.panelState()
  readonly property int selectedIndex: root.viewState.selectedIndex
  readonly property int editingLine: root.viewState.editingLine
  readonly property int pendingAppendCount: root.viewState.pendingAppendCount
  readonly property bool todoMenuOpen: root.viewState.todoMenuOpen
  readonly property var todoMenuTodo: root.viewState.todoMenuTodo
  property real todoMenuX: 0
  property real todoMenuY: 0

  readonly property var status: hasWatcher ? watcher.view : Model.snapshot()
  readonly property string date: hasWatcher ? String(watcher.viewDate || "") : ""
  readonly property var todos: status.todos
  readonly property bool searchAvailable: root.todos.length >= 3
  readonly property var weekDays: hasWatcher ? (watcher.weekDays || []) : []

  readonly property bool vaultSetupError: Model.isVaultSetupError(status)
  readonly property string metaText: Model.metaLine(status)
  readonly property var shownTodos: Model.visibleTodos(status, root.openOnly, root.searchText, root.sortOrder)
  readonly property string emptyText: Model.emptyMessage(status, root.openOnly, root.searchText)
  readonly property color iconColor: root.status.state === "error" ? root.urgent : root.foreground
  readonly property var selectedTodo: (selectedIndex >= 0 && selectedIndex < shownTodos.length)
    ? shownTodos[selectedIndex] : null

  function applyPanel(event) {
    root.viewState = Model.panelReduce(root.viewState, event)
    return root.viewState
  }

  function clearSearch() {
    root.searchText = ""
    if (searchField)
      searchField.text = ""
  }

  onSearchAvailableChanged: {
    if (!root.searchAvailable) {
      root.clearSearch()
      if (searchField.activeFocus) inputField.forceActiveFocus()
    }
  }

  function focusCapture() {
    if (root.vaultSetupError)
      vaultPathField.forceActiveFocus()
    else
      inputField.forceActiveFocus()
  }

  // Forward to the host widget; a no-op before `injectPanel` runs.
  function call(name, args) {
    if (hasWatcher && typeof watcher[name] === "function")
      watcher[name].apply(watcher, args || [])
  }

  function addTodo(underSelected) {
    if (!hasWatcher) return
    if (String(inputField.text || "").trim() === "") return
    var underLine = undefined
    if (underSelected === true && root.selectedTodo)
      underLine = root.selectedTodo.line
    if (underSelected !== true) {
      root.clearSearch()
      root.applyPanel({ type: "appendStarted" })
    }
    root.call("addTodo", [inputField.text, underLine])
    inputField.text = ""
  }

  function todoAction(name, todo) {
    if (!todo || !hasWatcher) return
    root.closeTodoMenu()
    root.call(name, [todo.line, todo.text, true])
  }

  function deleteTodo(todo) {
    root.todoAction("deleteTodo", todo)
  }

  function closeTodoMenu() {
    root.applyPanel({ type: "closeMenu" })
  }

  function openTodoMenu(item, todo) {
    if (!item || !todo) return
    root.applyPanel({ type: "openMenu", todo: todo })
    Qt.callLater(function() {
      if (!root.todoMenuOpen || !item || !todoMenuCard) return
      var p = item.mapToItem(keyCatcher, 0, item.height)
      var pad = tokens.rowGap
      var w = todoMenuCard.width
      var h = todoMenuCard.height
      root.todoMenuX = Math.max(pad, Math.min(p.x, keyCatcher.width - w - pad))
      root.todoMenuY = Math.max(pad, Math.min(p.y, keyCatcher.height - h - pad))
    })
  }

  function indentSelected(delta) {
    if (!root.selectedTodo) return
    root.call("indentTodo", [root.selectedTodo.line, root.selectedTodo.text, delta])
  }

  function navigate(name, args) {
    if (!hasWatcher) return
    root.cancelEdit()
    root.call(name, args)
  }

  function switchPanel(direction) {
    // Panel only exists inside BarWidget; there is no standalone identity.
    if (!root.hostWidget) return false
    if (root.bar && typeof root.bar.switchPanelFrom === "function")
      return root.bar.switchPanelFrom(root.hostWidget, direction)
    return false
  }

  function cancelEdit() {
    root.applyPanel({ type: "cancelEdit" })
  }

  function startEdit(todo) {
    if (!todo) return
    root.applyPanel({ type: "startEdit", todo: todo })
  }

  function commitEdit(line, newText) {
    var cmd = Model.panelEditCommand(root.viewState, newText)
    if (cmd) root.call("editTodo", [line, cmd.expectText, cmd.text])
    root.cancelEdit()
  }

  function moveSelection(dy) {
    root.applyPanel({ type: "move", dy: dy, count: root.shownTodos.length })
    root.scrollSelectedIntoView()
  }

  function activateSelected() {
    if (!root.selectedTodo) return
    root.call("toggleTodo", [root.selectedTodo.line, root.selectedTodo.text])
  }

  function scrollItemIntoView(item) {
    if (!panelFlick || !item) return
    Qt.callLater(function() {
      if (!item) return
      var margin = tokens.rowGap
      var point = item.mapToItem(panelFlick.contentItem, 0, 0)
      var top = point.y
      var bottom = top + item.height
      var viewTop = panelFlick.contentY
      var viewBottom = viewTop + panelFlick.height
      var maxY = Math.max(0, panelFlick.contentHeight - panelFlick.height)
      if (top < viewTop + margin)
        panelFlick.contentY = Math.max(0, top - margin)
      else if (bottom > viewBottom - margin)
        panelFlick.contentY = Math.min(maxY, bottom + margin - panelFlick.height)
    })
  }

  function scrollSelectedIntoView() {
    if (root.selectedIndex < 0 || root.selectedIndex >= root.shownTodos.length) return
    var kids = todoColumn.children
    for (var i = 0; i < kids.length; i++) {
      if (kids[i].todoIndex === root.selectedIndex) {
        root.scrollItemIntoView(kids[i])
        return
      }
    }
  }

  onShownTodosChanged: {
    root.applyPanel({ type: "shownChanged", todos: root.shownTodos })
  }

  onTodosChanged: {
    var pendingBefore = root.pendingAppendCount
    var next = root.applyPanel({
      type: "todosChanged",
      count: root.shownTodos.length,
      sortOrder: root.sortOrder
    })
    if (pendingBefore > 0 && next.pendingAppendCount < pendingBefore) {
      Qt.callLater(function() {
        if (root.sortOrder === "newest") {
          if (panelFlick) panelFlick.contentY = 0
        } else {
          root.scrollSelectedIntoView()
        }
      })
    }
  }

  // `viewFailureSeq` changes on every failure, even a repeated identical one,
  // so the optimistic counter is always disarmed.
  readonly property int viewFailureSeq: hasWatcher ? Number(watcher.viewFailureSeq || 0) : 0
  onViewFailureSeqChanged: root.applyPanel({ type: "viewFailed" })

  onDateChanged: {
    root.applyPanel({ type: "dateChanged" })
    if (panelFlick) panelFlick.contentY = 0
  }

  onOpenedChanged: {
    if (root.opened) {
      root.clearSearch()
      root.applyPanel({ type: "open" })
      if (panelFlick) panelFlick.contentY = 0
      Qt.callLater(root.focusCapture)
    } else {
      root.applyPanel({ type: "close" })
    }
  }

  component PlainText: Text {
    textFormat: Text.PlainText
    color: root.foreground
    font.family: root.fontFamily
    font.pixelSize: tokens.fontBody
  }

  component ActionButton: PanelActionButton {
    foreground: root.foreground
    fontFamily: root.fontFamily
    fontSize: tokens.fontCaption
    size: tokens.actionButtonSize
  }

  component TextButton: Button {
    bordered: true
    foreground: root.foreground
    fontFamily: root.fontFamily
    fontSize: tokens.fontCaption
    horizontalPadding: tokens.controlPaddingX
    verticalPadding: tokens.controlPaddingY
    implicitHeight: tokens.controlSize
  }

  component CheckMark: BorderSurface {
    id: checkMark
    property bool markChecked: false
    property bool markHovered: false
    color: markChecked ? Style.selectedFillFor(root.foreground, root.accent) : "transparent"
    borderSpec: Border.controlSpec(
      markChecked ? "selected" : (markHovered ? "hover" : "normal"),
      root.foreground,
      root.accent)

    PlainText {
      anchors.centerIn: parent
      visible: checkMark.markChecked
      text: "\u2713"
      font.pixelSize: tokens.fontCaption
      font.bold: true
    }
  }

  KeyboardPanel {
    id: panel
    anchorItem: root.anchorItem
    owner: root
    bar: root.bar
    open: root.opened
    focusTarget: keyCatcher
    contentWidth: panel.fittedContentWidth(tokens.panelMaxWidth)
    contentHeight: panel.fittedContentHeight(
      headerColumn.implicitHeight
        + (root.vaultSetupError
          ? 0
          : tokens.sectionGap + todoViewportContent.implicitHeight
            + tokens.sectionGap + addTodoFooter.implicitHeight),
      tokens.panelMaxHeight)

    PanelKeyCatcher {
      id: keyCatcher
      anchors.fill: parent
      blocked: inputField.activeFocus || searchField.activeFocus
        || vaultPathField.activeFocus || root.editingLine >= 0 || root.todoMenuOpen
      onCloseRequested: {
        if (root.todoMenuOpen) {
          root.closeTodoMenu()
          return
        }
        root.close()
      }
      onTabRequested: function(direction) { root.switchPanel(direction) }
      onActivateRequested: root.activateSelected()
      onDeleteRequested: root.deleteTodo(root.selectedTodo)
      onTextKey: function(t) {
        if (t === "/" && root.searchAvailable) {
          searchField.forceActiveFocus()
        } else if (t === "[") {
          root.indentSelected(-1)
        } else if (t === "]") {
          root.indentSelected(1)
        } else if (t === "u" || t === "U") {
          root.call("undoLast")
        } else if (t === "e" || t === "E") {
          root.startEdit(root.selectedTodo)
        }
      }
      onMoveRequested: function(dx, dy) {
        if (dy === 0) return
        root.moveSelection(dy)
      }

      Column {
        id: headerColumn
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        spacing: tokens.sectionGap

          PanelHero {
            width: parent.width
            title: "Obsidian Daily"
            meta: root.date !== "" ? root.date : "Daily note"
            foreground: root.foreground
            fontFamily: root.fontFamily

            iconComponent: Component {
              ObsidianIcon {
                iconSize: tokens.heroIconSize
                color: root.iconColor
              }
            }

            trailingControl: Component {
              RowLayout {
                spacing: tokens.inlineGap

                ActionButton {
                  Layout.alignment: Qt.AlignVCenter
                  iconText: "\u2190"
                  tooltipText: "Previous day"
                  onClicked: root.navigate("shiftView", [-1])
                }

                TextButton {
                  Layout.alignment: Qt.AlignVCenter
                  text: "Today"
                  enabled: !root.status.isToday
                  opacity: enabled ? 1 : tokens.disabledOpacity
                  onClicked: root.navigate("goToday")
                }

                ActionButton {
                  Layout.alignment: Qt.AlignVCenter
                  iconText: "\u2192"
                  tooltipText: "Next day"
                  onClicked: root.navigate("shiftView", [1])
                }

                ActionButton {
                  Layout.alignment: Qt.AlignVCenter
                  iconText: "\u2197"
                  tooltipText: "Open in Obsidian"
                  onClicked: root.call("openInObsidian")
                }
              }
            }
          }

          PanelSeparator {
            width: parent.width
            foreground: root.foreground
          }

          // Guided vault setup when the path is missing or invalid.
          Column {
            width: parent.width
            spacing: tokens.formGap
            visible: root.vaultSetupError

            PanelSectionHeader {
              width: parent.width
              text: "Connect your vault"
              color: root.foreground
              foreground: root.foreground
              fontFamily: root.fontFamily
              fontSize: tokens.fontTitle
            }

            PlainText {
              width: parent.width
              text: root.status.error !== ""
                ? root.status.error
                : "Set your Obsidian vault path to get started."
              color: root.status.error !== "" ? root.urgent : root.dim
              wrapMode: Text.WordWrap
            }

            GuardedTextField {
              id: vaultPathField
              width: parent.width
              placeholderText: "~/Documents/vault"
              foreground: root.foreground
              font.family: root.fontFamily
              font.pixelSize: tokens.fontBody
              Keys.onEscapePressed: root.close()
              onAccepted: root.call("saveVaultPath", [vaultPathField.text])
            }

            TextButton {
              text: "Save vault path"
              onClicked: root.call("saveVaultPath", [vaultPathField.text])
            }
          }

          // Main todo chrome — hidden while vault setup is required.
          Column {
            width: parent.width
            spacing: tokens.sectionGap
            visible: !root.vaultSetupError

            // Week strip: seven day cells with open-count dots.
            RowLayout {
              width: parent.width
              spacing: tokens.inlineGap
              visible: root.weekDays.length > 0

              Repeater {
                model: root.weekDays

                delegate: CursorSurface {
                  id: dayCell
                  required property var modelData
                  property bool hovered: dayMouse.containsMouse
                  Layout.fillWidth: true
                  Layout.preferredHeight: tokens.dayCellHeight
                  foreground: root.foreground
                  accent: root.accent
                  hasCursor: dayCell.hovered
                  current: modelData.date === root.date
                  bordered: true

                  MouseArea {
                    id: dayMouse
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.navigate("goToDate", [modelData.date])
                  }

                  Column {
                    anchors.centerIn: parent
                    spacing: tokens.inlineGap

                    PlainText {
                      anchors.horizontalCenter: parent.horizontalCenter
                      text: Model.weekdayShort(modelData.date)
                      color: modelData.isToday ? root.accent : root.dim
                      font.pixelSize: tokens.fontCaption
                    }

                    PlainText {
                      anchors.horizontalCenter: parent.horizontalCenter
                      text: {
                        var parts = String(modelData.date || "").split("-")
                        return parts.length === 3 ? String(Number(parts[2])) : ""
                      }
                      color: modelData.date === root.date ? root.foreground
                        : (modelData.isToday ? root.accent : root.dim)
                      font.pixelSize: tokens.fontBody
                      font.bold: modelData.date === root.date
                    }

                    Rectangle {
                      id: weekDayDot
                      anchors.horizontalCenter: parent.horizontalCenter
                      width: tokens.dayDotSize
                      height: tokens.dayDotSize
                      radius: width / 2
                      // Solid dot for days with open work; hollow dot for
                      // days that only hold done todos (e.g. archived notes).
                      readonly property bool hasOpen: modelData.openCount > 0
                      readonly property bool hasDone: modelData.exists && modelData.doneCount > 0
                      visible: hasOpen || hasDone
                      color: hasOpen ? (modelData.date === root.date ? root.accent : root.foreground) : "transparent"
                      border.width: hasOpen ? 0 : tokens.hairline
                      border.color: modelData.date === root.date ? root.accent : root.foreground
                      opacity: modelData.exists ? 1.0 : tokens.mutedOpacity
                    }

                    Item {
                      width: tokens.dayDotSize
                      height: tokens.dayDotSize
                      visible: !weekDayDot.visible
                    }
                  }
                }
              }
            }

            Column {
              width: parent.width
              spacing: tokens.rowGap

              RowLayout {
                width: parent.width
                spacing: tokens.rowGap
                visible: root.searchAvailable

                GuardedTextField {
                  id: searchField
                  Layout.fillWidth: true
                  placeholderText: "Search todos… (press /)"
                  foreground: root.foreground
                  font.family: root.fontFamily
                  font.pixelSize: tokens.fontBody
                  text: root.searchText
                  onTextChanged: {
                    if (searchField.text !== root.searchText)
                      root.searchText = searchField.text
                  }
                  Keys.onEscapePressed: {
                    if (root.searchText !== "") {
                      root.clearSearch()
                      inputField.forceActiveFocus()
                    } else {
                      root.close()
                    }
                  }
                }

                TextButton {
                  visible: root.searchText !== ""
                  text: "Clear"
                  onClicked: {
                    root.clearSearch()
                    searchField.forceActiveFocus()
                  }
                }
              }

              RowLayout {
                width: parent.width
                visible: root.status.isToday && root.status.carryOverCount > 0

                Item { Layout.fillWidth: true }

                TextButton {
                  text: "Carry over " + root.status.carryOverCount
                    + (root.status.carryOverCount === 1 ? " todo" : " todos")
                  onClicked: root.call("carryOver")
                }
              }
            }

            RowLayout {
              width: parent.width
              spacing: tokens.rowGap
              visible: root.todos.length > 0

              PlainText {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignVCenter
                text: root.metaText
                color: root.dim
                font.pixelSize: tokens.fontCaption
                elide: Text.ElideRight
                wrapMode: Text.NoWrap
              }

              CheckBox {
                id: hideDoneCheck
                text: "Hide done"
                checked: root.openOnly
                spacing: tokens.rowGap
                leftPadding: 0
                rightPadding: 0
                topPadding: 0
                bottomPadding: 0
                Layout.alignment: Qt.AlignVCenter
                onToggled: root.openOnly = checked

                indicator: CheckMark {
                  implicitWidth: tokens.checkboxSize
                  implicitHeight: tokens.checkboxSize
                  x: 0
                  y: (hideDoneCheck.height - height) / 2
                  radius: tokens.controlRadius
                  markChecked: hideDoneCheck.checked
                  markHovered: hideDoneCheck.hovered || hideDoneCheck.activeFocus
                }

                contentItem: PlainText {
                  leftPadding: hideDoneCheck.indicator.width + hideDoneCheck.spacing
                  text: hideDoneCheck.text
                  color: hideDoneCheck.hovered || hideDoneCheck.activeFocus
                    ? root.foreground : root.dim
                  font.pixelSize: tokens.fontCaption
                  verticalAlignment: Text.AlignVCenter
                }
              }

              TextButton {
                id: sortButton
                Layout.alignment: Qt.AlignVCenter
                text: root.sortOrder === "newest" ? "Sort: Newest ▾"
                  : root.sortOrder === "openFirst" ? "Sort: Open first ▾"
                  : root.sortOrder === "alphabetical" ? "Sort: A–Z ▾"
                  : "Sort: File ▾"
                onClicked: {
                  root.sortOrder = root.sortOrder === "newest" ? "openFirst"
                    : root.sortOrder === "openFirst" ? "alphabetical"
                    : root.sortOrder === "alphabetical" ? "default"
                    : "newest"
                }
              }
            }
          }
        }

      Flickable {
        id: panelFlick
        anchors.top: headerColumn.bottom
        anchors.topMargin: visible ? tokens.sectionGap : 0
        anchors.left: parent.left
        anchors.leftMargin: -tokens.hoverBleed
        anchors.right: parent.right
        anchors.rightMargin: -tokens.hoverBleed
        anchors.bottom: addTodoFooter.top
        anchors.bottomMargin: visible ? tokens.sectionGap : 0
        visible: !root.vaultSetupError
        contentWidth: width
        contentHeight: todoViewportContent.implicitHeight
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        flickableDirection: Flickable.VerticalFlick
        interactive: contentHeight > height
        ScrollBar.vertical: ScrollBar { policy: ScrollBar.AsNeeded }

        Column {
          id: todoViewportContent
          width: panelFlick.width

          PlainText {
            x: tokens.listInset
            width: parent.width - tokens.listInset * 2
            visible: root.shownTodos.length === 0
            topPadding: tokens.emptyStatePaddingY
            bottomPadding: tokens.emptyStatePaddingY
            text: root.emptyText
            color: root.dim
            wrapMode: Text.WordWrap
            horizontalAlignment: Text.AlignHCenter
          }

          Column {
            id: todoColumn
            x: tokens.listInset
            width: parent.width - tokens.listInset * 2
            spacing: tokens.inlineGap
            visible: root.shownTodos.length > 0

                Repeater {
                  model: root.shownTodos

                  delegate: CursorSurface {
                    id: todoRow
                    required property var modelData
                    required property int index
                    property int todoIndex: index
                    property bool hovered: todoMouse.containsMouse || checkboxMouse.containsMouse || (deleteButton && deleteButton.isHovered)
                    x: -tokens.listInset
                    width: todoColumn.width + tokens.listInset * 2
                    implicitHeight: todoInner.implicitHeight + tokens.rowGap
                    foreground: root.foreground
                    accent: root.accent
                    hasCursor: root.selectedIndex === index || todoRow.hovered
                    current: false

                    MouseArea {
                      id: todoMouse
                      anchors.fill: parent
                      hoverEnabled: true
                      enabled: root.editingLine !== modelData.line
                      cursorShape: Qt.PointingHandCursor
                      acceptedButtons: Qt.LeftButton | Qt.RightButton
                      onClicked: function(mouse) {
                        root.applyPanel({ type: "select", index: index })
                        if (mouse.button === Qt.RightButton) {
                          root.openTodoMenu(todoRow, modelData)
                          return
                        }
                        if (root.todoMenuOpen) {
                          root.closeTodoMenu()
                          return
                        }
                      }
                      onDoubleClicked: {
                        root.applyPanel({ type: "select", index: index })
                        root.closeTodoMenu()
                        root.startEdit(modelData)
                      }
                    }

                    PanelToolTip {
                      visible: (todoMouse.containsMouse || checkboxMouse.containsMouse) && root.editingLine !== modelData.line && modelData.text.length > 0 && todoText.truncated
                      text: modelData.text
                      fontFamily: root.fontFamily
                    }

                    RowLayout {
                      id: todoInner
                      anchors.left: parent.left
                      anchors.right: parent.right
                      anchors.verticalCenter: parent.verticalCenter
                      anchors.leftMargin: tokens.listInset
                        + (modelData.depth || 0) * tokens.indentStep
                      anchors.rightMargin: tokens.listInset
                      spacing: tokens.rowGap

                      Item {
                        Layout.preferredWidth: tokens.checkboxSize
                        Layout.preferredHeight: tokens.checkboxSize
                        Layout.alignment: Qt.AlignVCenter

                        CheckMark {
                          anchors.fill: parent
                          radius: tokens.controlRadius
                          markChecked: modelData.checked === true
                          markHovered: checkboxMouse.containsMouse
                        }

                        MouseArea {
                          id: checkboxMouse
                          anchors.fill: parent
                          anchors.margins: -tokens.hitSlop
                          hoverEnabled: true
                          cursorShape: Qt.PointingHandCursor
                          onClicked: function(mouse) {
                            root.applyPanel({ type: "select", index: index })
                            if (root.todoMenuOpen) {
                              root.closeTodoMenu()
                            }
                            root.call("toggleTodo", [modelData.line, modelData.text])
                          }
                        }
                      }

                      GuardedTextField {
                        id: editField
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignVCenter
                        visible: root.editingLine === modelData.line
                        text: modelData.text
                        foreground: root.foreground
                        font.family: root.fontFamily
                        font.pixelSize: tokens.fontBody
                        onVisibleChanged: {
                          if (visible) {
                            text = modelData.text
                            forceActiveFocus()
                            selectAll()
                          }
                        }
                        onAccepted: root.commitEdit(modelData.line, editField.text)
                        Keys.onEscapePressed: root.cancelEdit()
                      }

                      PlainText {
                        id: todoText
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignVCenter
                        visible: root.editingLine !== modelData.line
                        text: modelData.text
                        color: modelData.checked ? root.dim : root.foreground
                        font.strikeout: modelData.checked === true
                        elide: Text.ElideRight
                        wrapMode: Text.NoWrap
                      }

                      ActionButton {
                        id: deleteButton
                        Layout.alignment: Qt.AlignVCenter
                        property bool isHovered: false
                        readonly property bool shown: (todoRow.hovered || isHovered || root.selectedIndex === index) && root.editingLine !== modelData.line
                        opacity: shown ? 1 : 0
                        enabled: shown
                        iconText: "\u2715"
                        tooltipText: "Delete todo"
                        foreground: root.dim
                        hoverColor: root.urgent
                        onHovered: function(h) { isHovered = h }
                        onClicked: {
                          root.applyPanel({ type: "select", index: index })
                          if (root.todoMenuOpen) root.closeTodoMenu()
                          root.deleteTodo(modelData)
                        }
                      }
                    }
                  }
                }
          }
        }
      }

      Column {
        id: addTodoFooter
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        visible: !root.vaultSetupError
        height: visible ? implicitHeight : 0
        spacing: tokens.rowGap

        RowLayout {
          width: parent.width
          spacing: tokens.rowGap

          GuardedTextField {
            id: inputField
            Layout.fillWidth: true
            placeholderText: "Add a todo…"
            foreground: root.foreground
            font.family: root.fontFamily
            font.pixelSize: tokens.fontBody
            onAccepted: root.addTodo(false)
            Keys.onEscapePressed: root.close()
            interceptKey: function(event) {
              if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                  && (event.modifiers & Qt.ShiftModifier)) {
                root.addTodo(true)
                return true
              }
              if (event.text === "/" && inputField.text === "" && root.searchAvailable) {
                searchField.forceActiveFocus()
                return true
              }
              return false
            }
          }

          ActionButton {
            iconText: "+"
            tooltipText: "Add todo"
            bordered: true
            enabled: String(inputField.text || "").trim() !== ""
            opacity: enabled ? 1 : tokens.disabledOpacity
            onClicked: root.addTodo(false)
          }
        }
      }

      Item {
        anchors.fill: parent
        visible: root.todoMenuOpen
        z: 20

        MouseArea {
          anchors.fill: parent
          acceptedButtons: Qt.AllButtons
          onPressed: root.closeTodoMenu()
        }

        BorderSurface {
          id: todoMenuCard
          x: root.todoMenuX
          y: root.todoMenuY
          width: tokens.menuWidth
          implicitHeight: todoMenuColumn.implicitHeight + tokens.menuInset * 2
          color: Color.popups.background
          borderSpec: Border.localOrSurfaceSpec("popups", "border", Color.popups.border, Color.popups.border, tokens.hairline)
          radius: tokens.surfaceRadius

          Column {
            id: todoMenuColumn
            x: tokens.menuInset
            y: tokens.menuInset
            width: parent.width - tokens.menuInset * 2
            spacing: tokens.menuRowGap

            Repeater {
              model: [
                { label: "Do tomorrow", action: "defer" },
                { label: "Delete", action: "delete" }
              ]

              delegate: Rectangle {
                required property var modelData
                required property int index
                property bool hovered: menuRowMouse.containsMouse
                width: todoMenuColumn.width
                height: tokens.menuRowHeight
                color: hovered
                  ? (modelData.action === "delete"
                    ? Style.hoverFillFor(root.urgent, root.urgent)
                    : Style.hoverFillFor(root.foreground, root.accent))
                  : "transparent"
                radius: tokens.controlRadius

                PlainText {
                  anchors.left: parent.left
                  anchors.right: parent.right
                  anchors.verticalCenter: parent.verticalCenter
                  anchors.leftMargin: tokens.controlPaddingX
                  anchors.rightMargin: tokens.controlPaddingX
                  text: modelData.label
                  color: hovered
                    ? (modelData.action === "delete"
                      ? Style.hoverStateColor(root.urgent, root.urgent)
                      : Style.hoverStateColor(root.foreground, root.accent))
                    : (modelData.action === "delete" ? root.urgent : root.foreground)
                  elide: Text.ElideRight
                }

                MouseArea {
                  id: menuRowMouse
                  anchors.fill: parent
                  hoverEnabled: true
                  cursorShape: Qt.PointingHandCursor
                  acceptedButtons: Qt.LeftButton
                  onClicked: {
                    if (modelData.action === "defer")
                      root.todoAction("deferTodo", root.todoMenuTodo)
                    else
                      root.deleteTodo(root.todoMenuTodo)
                  }
                }
              }
            }
          }
        }
      }
    }
  }
}
