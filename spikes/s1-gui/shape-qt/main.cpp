// usage: shape-qt <shape.qml> <out.png> [text-file] [pixel-size]
#include <QFile>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QUrl>
int main(int argc, char **argv) {
    QGuiApplication app(argc, argv);
    QQmlApplicationEngine engine;
    QString textPath = argc > 3 ? QString::fromLocal8Bit(argv[3]) : QStringLiteral("shaping_lines.txt");
    QFile f(textPath);
    f.open(QIODevice::ReadOnly);
    engine.rootContext()->setContextProperty("shapingText", QString::fromUtf8(f.readAll()).trimmed());
    engine.rootContext()->setContextProperty("shapingSize", argc > 4 ? QString(argv[4]).toInt() : 26);
    engine.rootContext()->setContextProperty("outPath", QString::fromLocal8Bit(argv[2]));
    engine.load(QUrl::fromLocalFile(QString::fromLocal8Bit(argv[1])));
    if (engine.rootObjects().isEmpty()) return 1;
    return app.exec();
}
