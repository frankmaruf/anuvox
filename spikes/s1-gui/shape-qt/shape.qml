import QtQuick
import QtQuick.Window
Window {
    id: win
    width: 900; height: 440; visible: true; title: "anuvox-s1-qt"; color: "#101010"
    Rectangle { anchors.fill: parent; color: "#101010" }
    Text { x: 20; y: 20; color: "#f0f0f0"; font.pixelSize: shapingSize; text: shapingText }
    Timer {
        interval: 1200; running: true
        onTriggered: win.contentItem.grabToImage(function(r) { r.saveToFile(outPath); Qt.quit() })
    }
}
