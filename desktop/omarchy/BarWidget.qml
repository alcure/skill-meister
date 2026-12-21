import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui

BarWidget {
  id: root
  moduleName: "alcure.skill-meister"

  property bool popupOpen: false
  property bool syncBusy: false
  property bool hasData: false
  property bool remoteOk: false
  property int activeSkills: 0
  property int totalSkills: 0
  property int onDemandSkills: 0
  property int activeTokens: 0
  property int savedTokens: 0
  property int reclaimableTokens: 0
  property int totalEvents: 0
  property int machineCount: 1
  property int advisorCount: 0
  property var topSkills: []
  property var groupsList: []
  property string statusOut: ""
  property string syncOut: ""

  readonly property int refreshIntervalSec: Math.max(30, Math.min(3600,
    Number(setting("refreshIntervalSec", 120)) || 120))
  readonly property bool showTokens: setting("showTokens", true) !== false
  readonly property color fgColor: button.foreground
  readonly property color popText: Commons.Color.popups.text
  readonly property color popDim: Qt.darker(popText, 1.45)
  readonly property color accentColor: Commons.Color.accent
  readonly property color trackColor: Style.selectedFillFor(popText, accentColor)

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  Commons.Translations { id: strings; directory: Qt.resolvedUrl("i18n") }

  function close() {
    popupOpen = false
  }

  function open() {
    popupOpen = true
    refresh()
  }

  function toggle() {
    if (popupOpen) close()
    else open()
  }

  function fmtTok(n) {
    var v = Math.max(0, Math.round(Number(n) || 0))
    if (v >= 1000) return Commons.I18n.formatNumber(v / 1000.0, 1) + "k"
    return Commons.I18n.formatNumber(v, 0)
  }

  function clampStr(v, maxLen) {
    var s = String(v || "").replace(/[\r\n\t]+/g, " ").trim()
    return s.length > maxLen ? s.slice(0, maxLen) : s
  }

  function barLabel() {
    if (!hasData) return ""
    if (showTokens) return String(activeSkills) + " · " + fmtTok(activeTokens)
    return String(activeSkills)
  }

  function refresh() {
    if (statusProc.running) return
    statusOut = ""
    statusProc.running = true
  }

  function triggerSync() {
    if (syncProc.running) return
    syncBusy = true
    syncOut = ""
    syncProc.running = true
  }

  function runFixed(cmd) {
    if (root.bar) root.bar.run(cmd)
    root.close()
  }

  function applyStatusJson(raw) {
    var trimmed = String(raw || "").trim()
    if (trimmed === "" || trimmed.length > 262144) return
    try {
      var data = JSON.parse(trimmed)
      if (!data || typeof data !== "object") return
      var st = data.stats || {}
      root.remoteOk = data.remote_ok === true
      root.activeSkills = Math.max(0, parseInt(st.native_skills, 10) || 0)
      root.totalSkills = Math.max(0, parseInt(st.total_skills, 10) || 0)
      root.onDemandSkills = Math.max(0, parseInt(st.on_demand_skills, 10) || 0)
      root.activeTokens = Math.max(0, parseInt(st.active_catalog_tokens, 10) || 0)
      root.savedTokens = Math.max(0, parseInt(st.saved_catalog_tokens, 10) || 0)
      root.reclaimableTokens = Math.max(0, parseInt(st.reclaimable_tokens, 10) || 0)
      root.totalEvents = Math.max(0, parseInt(st.total_usage_events, 10) || 0)
      root.machineCount = Math.max(1, parseInt(st.total_machines, 10) || 1)
      root.advisorCount = Math.max(0, parseInt(data.advisor_count, 10) || 0)

      var skills = Array.isArray(data.top_skills) ? data.top_skills.slice(0, 5) : []
      var cleanSkills = []
      for (var i = 0; i < skills.length; i++) {
        var sk = skills[i] || {}
        var sid = clampStr(sk.skill_id, 42)
        if (sid !== "") {
          cleanSkills.push({ id: sid, uses: Math.max(0, parseInt(sk.use_count, 10) || 0) })
        }
      }
      root.topSkills = cleanSkills

      var groups = Array.isArray(data.groups) ? data.groups.slice(0, 8) : []
      var cleanGroups = []
      for (var j = 0; j < groups.length; j++) {
        var g = groups[j] || {}
        var gname = clampStr(g.name || g.id, 30)
        if (gname !== "") {
          cleanGroups.push({
            name: gname,
            count: Math.max(0, parseInt(g.count, 10) || 0),
            on: g.enabled !== false
          })
        }
      }
      root.groupsList = cleanGroups
      root.hasData = true
    } catch (_err) {
      // Keep previous reading on malformed output.
    }
  }

  Timer {
    interval: root.refreshIntervalSec * 1000
    running: true
    repeat: true
    triggeredOnStart: true
    onTriggered: root.refresh()
  }

  Process {
    id: statusProc
    running: false
    command: ["/usr/bin/env", "skill-meister", "status", "--json"]
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: root.statusOut = text
    }
    onExited: function(exitCode) {
      if (exitCode === 0) root.applyStatusJson(root.statusOut)
    }
  }

  Process {
    id: syncProc
    running: false
    command: ["/usr/bin/env", "skill-meister", "sync", "--apply"]
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: root.syncOut = text
    }
    onExited: function(_exitCode) {
      root.syncBusy = false
      root.refresh()
    }
  }

  WidgetButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: " "
    labelVisible: false
    hasVisualContent: true
    horizontalMargin: 8
    fixedWidth: root.bar && root.bar.vertical ? -1 : chipRow.implicitWidth
    tooltipText: root.hasData
      ? strings.t("tooltip").arg(String(root.activeSkills)).arg(root.fmtTok(root.activeTokens))
      : strings.t("title")
    onPressed: function(mouseButton) {
      if (mouseButton === Qt.RightButton) {
        root.runFixed("skill-meister open --webapp")
      } else {
        root.toggle()
      }
    }

    Row {
      id: chipRow
      anchors.centerIn: parent
      spacing: Style.space(5)

      BrandMark {
        anchors.verticalCenter: parent.verticalCenter
        foreground: root.fgColor
        iconSize: Math.max(18, Style.font.body + 5)
      }

      Text {
        anchors.verticalCenter: parent.verticalCenter
        visible: root.hasData && !(root.bar && root.bar.vertical)
        textFormat: Text.PlainText
        text: root.barLabel()
        color: root.fgColor
        font.family: root.bar ? root.bar.fontFamily : Style.font.family
        font.pixelSize: Style.font.bodySmall
        font.weight: Font.Medium
      }
    }
  }

  PopupCard {
    id: popup
    anchorItem: root
    bar: root.bar
    owner: root
    open: root.popupOpen
    contentWidth: popup.fittedContentWidth(Style.space(316))
    contentHeight: popup.fittedContentHeight(column.implicitHeight)

    Column {
      id: column
      width: parent.width
      spacing: Style.space(10)

      // Header row
      Row {
        width: parent.width
        spacing: Style.space(8)

        BrandMark {
          anchors.verticalCenter: parent.verticalCenter
          foreground: root.accentColor
          iconSize: Style.space(28)
        }

        Column {
          anchors.verticalCenter: parent.verticalCenter
          width: parent.width - Style.space(108)

          Text {
            textFormat: Text.PlainText
            text: strings.t("title")
            color: root.popText
            font.family: Style.font.family
            font.pixelSize: Style.font.subtitle
            font.bold: true
          }
          Text {
            textFormat: Text.PlainText
            text: strings.t("events.line").arg(Commons.I18n.formatNumber(root.totalEvents, 0))
            color: root.popDim
            font.family: Style.font.family
            font.pixelSize: Style.font.caption
          }
        }

        Rectangle {
          anchors.verticalCenter: parent.verticalCenter
          radius: Style.space(4)
          color: root.trackColor
          width: badgeTxt.implicitWidth + Style.space(10)
          height: badgeTxt.implicitHeight + Style.space(4)

          Text {
            id: badgeTxt
            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: root.syncBusy
              ? strings.t("badge.syncing")
              : (root.remoteOk ? strings.t("badge.remote").arg(String(root.machineCount)) : strings.t("badge.local"))
            color: root.accentColor
            font.family: Style.font.family
            font.pixelSize: Style.font.caption
            font.weight: Font.Medium
          }
        }
      }

      // KPI Strip
      Rectangle {
        width: parent.width
        height: kpiRow.implicitHeight + Style.space(14)
        radius: Style.space(6)
        color: root.trackColor

        Row {
          id: kpiRow
          anchors.centerIn: parent
          width: parent.width - Style.space(12)

          Column {
            width: parent.width / 3
            spacing: 2
            Text {
              textFormat: Text.PlainText
              text: strings.t("kpi.active")
              color: root.popDim
              font.family: Style.font.family
              font.pixelSize: Style.font.caption
            }
            Text {
              textFormat: Text.PlainText
              text: String(root.activeSkills) + "/" + String(root.totalSkills)
              color: root.popText
              font.family: Style.font.family
              font.pixelSize: Style.font.body
              font.bold: true
            }
          }

          Column {
            width: parent.width / 3
            spacing: 2
            Text {
              textFormat: Text.PlainText
              text: strings.t("kpi.prompt")
              color: root.popDim
              font.family: Style.font.family
              font.pixelSize: Style.font.caption
            }
            Text {
              textFormat: Text.PlainText
              text: "~" + root.fmtTok(root.activeTokens)
              color: root.popText
              font.family: Style.font.family
              font.pixelSize: Style.font.body
              font.bold: true
            }
          }

          Column {
            width: parent.width / 3
            spacing: 2
            Text {
              textFormat: Text.PlainText
              text: strings.t("kpi.saved")
              color: root.popDim
              font.family: Style.font.family
              font.pixelSize: Style.font.caption
            }
            Text {
              textFormat: Text.PlainText
              text: "~" + root.fmtTok(root.savedTokens)
              color: root.accentColor
              font.family: Style.font.family
              font.pixelSize: Style.font.body
              font.bold: true
            }
          }
        }
      }

      // Most used skills
      Column {
        width: parent.width
        spacing: Style.space(4)

        Text {
          textFormat: Text.PlainText
          text: strings.t("section.top")
          color: root.popDim
          font.family: Style.font.family
          font.pixelSize: Style.font.caption
          font.weight: Font.DemiBold
        }

        Text {
          visible: root.topSkills.length === 0
          textFormat: Text.PlainText
          text: strings.t("empty.usage")
          color: root.popDim
          font.family: Style.font.family
          font.pixelSize: Style.font.bodySmall
        }

        Repeater {
          model: root.topSkills
          delegate: Item {
            width: column.width
            height: Math.max(Style.space(18), skName.implicitHeight)
            Text {
              id: skName
              anchors.left: parent.left
              anchors.verticalCenter: parent.verticalCenter
              width: parent.width - Style.space(46)
              elide: Text.ElideRight
              textFormat: Text.PlainText
              text: modelData.id
              color: root.popText
              font.family: Style.font.family
              font.pixelSize: Style.font.bodySmall
            }
            Text {
              anchors.right: parent.right
              anchors.verticalCenter: parent.verticalCenter
              textFormat: Text.PlainText
              text: Commons.I18n.formatNumber(modelData.uses, 0)
              color: root.popDim
              font.family: Style.font.family
              font.pixelSize: Style.font.bodySmall
            }
          }
        }
      }

      // Advisor summary
      Column {
        width: parent.width
        spacing: Style.space(2)
        Text {
          textFormat: Text.PlainText
          text: strings.t("section.advisor")
          color: root.popDim
          font.family: Style.font.family
          font.pixelSize: Style.font.caption
          font.weight: Font.DemiBold
        }
        Text {
          width: parent.width
          wrapMode: Text.WordWrap
          textFormat: Text.PlainText
          text: root.advisorCount > 0
            ? strings.t("advisor.summary").arg(String(root.advisorCount)).arg(root.fmtTok(root.reclaimableTokens))
            : strings.t("advisor.healthy")
          color: root.popText
          font.family: Style.font.family
          font.pixelSize: Style.font.bodySmall
        }
      }

      // Groups summary
      Column {
        visible: root.groupsList.length > 0
        width: parent.width
        spacing: Style.space(4)
        Text {
          textFormat: Text.PlainText
          text: strings.t("section.groups")
          color: root.popDim
          font.family: Style.font.family
          font.pixelSize: Style.font.caption
          font.weight: Font.DemiBold
        }
        Flow {
          width: parent.width
          spacing: Style.space(5)
          Repeater {
            model: root.groupsList
            delegate: Rectangle {
              radius: Style.space(4)
              color: root.trackColor
              width: gLabel.implicitWidth + Style.space(10)
              height: gLabel.implicitHeight + Style.space(4)
              Text {
                id: gLabel
                anchors.centerIn: parent
                textFormat: Text.PlainText
                text: modelData.name + " (" + String(modelData.count) + ")"
                color: modelData.on ? root.popText : root.popDim
                font.family: Style.font.family
                font.pixelSize: Style.font.caption
              }
            }
          }
        }
      }

      // Divider
      Rectangle {
        width: parent.width
        height: 1
        color: root.trackColor
      }

      // Primary actions grid (2x2 + sync/refresh row)
      Grid {
        width: parent.width
        columns: 2
        rowSpacing: Style.space(6)
        columnSpacing: Style.space(6)

        Rectangle {
          width: (parent.width - Style.space(6)) / 2
          height: Style.space(30)
          radius: Style.space(6)
          color: webMouse.containsMouse ? Qt.lighter(root.accentColor, 1.12) : root.accentColor
          Behavior on color { ColorAnimation { duration: Style.duration(140); easing.type: Easing.OutCubic } }
          Text {
            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: strings.t("action.web")
            color: Commons.Color.background
            font.family: Style.font.family
            font.pixelSize: Style.font.bodySmall
            font.bold: true
          }
          MouseArea {
            id: webMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: root.runFixed("skill-meister open --webapp")
          }
        }

        Rectangle {
          width: (parent.width - Style.space(6)) / 2
          height: Style.space(30)
          radius: Style.space(6)
          color: tuiMouse.containsMouse ? Style.hoverFillFor(root.popText, root.accentColor) : root.trackColor
          Behavior on color { ColorAnimation { duration: Style.duration(140); easing.type: Easing.OutCubic } }
          Text {
            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: strings.t("action.tui")
            color: root.popText
            font.family: Style.font.family
            font.pixelSize: Style.font.bodySmall
            font.weight: Font.Medium
          }
          MouseArea {
            id: tuiMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: root.runFixed("omarchy-launch-tui skill-meister tui")
          }
        }

        Rectangle {
          width: (parent.width - Style.space(6)) / 2
          height: Style.space(28)
          radius: Style.space(6)
          color: advMouse.containsMouse ? Style.hoverFillFor(root.popText, root.accentColor) : root.trackColor
          Text {
            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: strings.t("action.advisor")
            color: root.popText
            font.family: Style.font.family
            font.pixelSize: Style.font.caption
          }
          MouseArea {
            id: advMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: root.runFixed("skill-meister open --webapp --path /advisor")
          }
        }

        Rectangle {
          width: (parent.width - Style.space(6)) / 2
          height: Style.space(28)
          radius: Style.space(6)
          color: grpMouse.containsMouse ? Style.hoverFillFor(root.popText, root.accentColor) : root.trackColor
          Text {
            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: strings.t("action.groups")
            color: root.popText
            font.family: Style.font.family
            font.pixelSize: Style.font.caption
          }
          MouseArea {
            id: grpMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: root.runFixed("skill-meister open --webapp --path /groups")
          }
        }
      }

      Row {
        width: parent.width
        spacing: Style.space(6)

        Rectangle {
          width: (parent.width - Style.space(6)) / 2
          height: Style.space(26)
          radius: Style.space(6)
          color: syncMouse.containsMouse ? Style.hoverFillFor(root.popText, root.accentColor) : "transparent"
          border.width: 1
          border.color: root.trackColor
          Text {
            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: root.syncBusy ? strings.t("badge.syncing") : strings.t("action.sync")
            color: root.popDim
            font.family: Style.font.family
            font.pixelSize: Style.font.caption
          }
          MouseArea {
            id: syncMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: root.triggerSync()
          }
        }

        Rectangle {
          width: (parent.width - Style.space(6)) / 2
          height: Style.space(26)
          radius: Style.space(6)
          color: refMouse.containsMouse ? Style.hoverFillFor(root.popText, root.accentColor) : "transparent"
          border.width: 1
          border.color: root.trackColor
          Text {
            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: strings.t("action.refresh")
            color: root.popDim
            font.family: Style.font.family
            font.pixelSize: Style.font.caption
          }
          MouseArea {
            id: refMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: root.refresh()
          }
        }
      }
    }
  }
}
