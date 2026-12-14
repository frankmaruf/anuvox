import QtQuick
import QtQuick.Window
import QtQuick.Effects
import Anuvox 1.0
Window {
    id: win
    width: 1280; height: 720; visible: true; title: "anuvox-s1-embed-qt"; color: "black"
    MpvObject { id: video; objectName: "video"; anchors.fill: parent; Component.onCompleted: load(mediaPath) }
    Item {
        id: island
        width: 620; height: 132; y: parent.height - 110 - height / 2
        property real t: 0
        NumberAnimation on t { from: 0; to: Math.PI * 2; duration: 4833; loops: Animation.Infinite }
        x: (win.width - width) / 2 + Math.sin(t) * (win.width - width) * 0.45
        ShaderEffectSource { id: src; sourceItem: video; sourceRect: Qt.rect(island.x, island.y, island.width, island.height); width: island.width; height: island.height; visible: false; live: true }
        Rectangle { id: mask; anchors.fill: parent; radius: 26; visible: false; layer.enabled: true }
        MultiEffect { source: src; anchors.fill: parent; blurEnabled: true; blur: 1.0; blurMax: 48; maskEnabled: true; maskSource: mask }
        Rectangle { anchors.fill: parent; radius: 26; color: "#6e000000"; border.color: "#28ffffff"; border.width: 1 }
        Text { x: 26; y: 22; text: "জানো, ইদানীং তোমাকে প্রায়ই স্বপ্নে দেখি।"; color: "#f0f0f0"; font.pixelSize: 24; font.family: "Noto Sans Bengali" }
        Text {
            x: 26; anchors.bottom: parent.bottom; anchors.bottomMargin: 22; color: "#ffb000"; font.pixelSize: 18; font.family: "Noto Sans Bengali"
            property real pos: 0
            Timer { interval: 100; running: true; repeat: true; onTriggered: parent.pos = video.timePos() }
            text: ("0" + Math.floor(pos / 60)).slice(-2) + ":" + (pos % 60).toFixed(2).padStart(5, "0") + "   1.00x   Dub • বাংলা"
        }
    }
}
