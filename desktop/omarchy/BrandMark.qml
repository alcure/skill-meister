import QtQuick
import qs.Commons

Item {
  id: root
  property string iconFile: "skill-meister.png"
  property string fallback: "󰚩"
  property color foreground: Color.foreground
  property real iconSize: Style.font.body + 4

  width: iconSize
  height: iconSize

  Image {
    id: artwork
    anchors.fill: parent
    source: Qt.resolvedUrl("icons/" + root.iconFile)
    fillMode: Image.PreserveAspectFit
    smooth: true
    mipmap: true
    sourceSize.width: Math.max(32, Math.round(width * 2))
    sourceSize.height: Math.max(32, Math.round(height * 2))
    cache: true
    visible: status === Image.Ready
  }

  Text {
    visible: artwork.status !== Image.Ready
    anchors.centerIn: parent
    textFormat: Text.PlainText
    text: root.fallback
    color: root.foreground
    font.family: Style.font.family
    font.pixelSize: Math.max(12, root.iconSize - 2)
  }
}
