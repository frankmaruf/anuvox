// S-1 embedding spike: Qt Quick (OpenGL RHI) + libmpv render API (throwaway).
// usage: embed-qt <main.qml> <media> <run-seconds> <shot.png> <label>
// Rust would drive this through cxx-qt in the real app; the rendering path is the same.
#include <QGuiApplication>
#include <QOpenGLContext>
#include <QOpenGLFramebufferObject>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQuickFramebufferObject>
#include <QQuickWindow>
#include <QElapsedTimer>
#include <QTimer>
#include <QImage>
#include <cstdio>
#include <vector>
#include <algorithm>
#include <mpv/client.h>
#include <mpv/render_gl.h>

static void *get_proc(void *, const char *name) {
    auto *ctx = QOpenGLContext::currentContext();
    return ctx ? reinterpret_cast<void *>(ctx->getProcAddress(QByteArray(name))) : nullptr;
}

class MpvObject;
class MpvRenderer : public QQuickFramebufferObject::Renderer {
public:
    explicit MpvRenderer(MpvObject *o) : obj(o) {}
    ~MpvRenderer() override { if (rc) mpv_render_context_free(rc); }
    QOpenGLFramebufferObject *createFramebufferObject(const QSize &size) override;
    void render() override;
    MpvObject *obj;
    mpv_render_context *rc = nullptr;
};

class MpvObject : public QQuickFramebufferObject {
    Q_OBJECT
public:
    mpv_handle *mpv;
    int renders = 0;
    mpv_render_context *rc = nullptr;
    MpvObject(QQuickItem *parent = nullptr) : QQuickFramebufferObject(parent) {
        mpv = mpv_create();
        mpv_set_option_string(mpv, "vo", "libmpv");
        mpv_set_option_string(mpv, "hwdec", "auto-safe");
        mpv_set_option_string(mpv, "ao", "null");
        mpv_set_option_string(mpv, "loop-file", "inf");
        mpv_initialize(mpv);
        setMirrorVertically(false);
    }
    Renderer *createRenderer() const override { return new MpvRenderer(const_cast<MpvObject *>(this)); }
    QString pending;
    bool ready = false;
    Q_INVOKABLE void load(const QString &f) { pending = f; if (ready) startPending(); }
    Q_INVOKABLE double timePos() { double v = 0; mpv_get_property(mpv, "time-pos", MPV_FORMAT_DOUBLE, &v); return v; }
    qint64 prop(const char *n) { int64_t v = -1; if (mpv_get_property(mpv, n, MPV_FORMAT_INT64, &v) < 0) v = -1; return v; }
    QString sprop(const char *n) { char *s = mpv_get_property_string(mpv, n); QString r = s ? QString::fromUtf8(s) : QString(); mpv_free(s); return r; }
public slots:
    void doUpdate() { update(); }
    void startPending() {
        ready = true;
        if (pending.isEmpty()) return;
        QByteArray b = pending.toUtf8(); pending.clear();
        const char *cmd[] = {"loadfile", b.constData(), nullptr};
        mpv_command(mpv, cmd);
    }
};

static void on_update(void *ctx) { QMetaObject::invokeMethod(static_cast<MpvObject *>(ctx), "doUpdate", Qt::QueuedConnection); }

QOpenGLFramebufferObject *MpvRenderer::createFramebufferObject(const QSize &size) {
    if (!rc) {
        mpv_opengl_init_params gl{get_proc, nullptr};
        std::vector<mpv_render_param> p{{MPV_RENDER_PARAM_API_TYPE, const_cast<char *>(MPV_RENDER_API_TYPE_OPENGL)},
                                        {MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, &gl}};
        void *wl = nullptr;
        if (auto *w = qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>()) wl = w->display();
        if (wl) p.push_back({MPV_RENDER_PARAM_WL_DISPLAY, wl});
        p.push_back({MPV_RENDER_PARAM_INVALID, nullptr});
        if (mpv_render_context_create(&rc, obj->mpv, p.data()) < 0) qFatal("mpv_render_context_create failed");
        mpv_render_context_set_update_callback(rc, on_update, obj);
        obj->rc = rc;
        fprintf(stderr, "wayland display: %s\n", wl ? "yes" : "no");
        QMetaObject::invokeMethod(obj, "startPending", Qt::QueuedConnection);
    }
    return QQuickFramebufferObject::Renderer::createFramebufferObject(size);
}

void MpvRenderer::render() {
    obj->window()->beginExternalCommands();
    QOpenGLFramebufferObject *fbo = framebufferObject();
    mpv_opengl_fbo mfbo{static_cast<int>(fbo->handle()), fbo->width(), fbo->height(), 0};
    int flip = 0, block = 0;
    mpv_render_param p[] = {{MPV_RENDER_PARAM_OPENGL_FBO, &mfbo}, {MPV_RENDER_PARAM_FLIP_Y, &flip},
                            {MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, &block}, {MPV_RENDER_PARAM_INVALID, nullptr}};
    mpv_render_context_render(rc, p);
    obj->renders++;
    obj->window()->endExternalCommands();
}

int main(int argc, char **argv) {
    QQuickWindow::setGraphicsApi(QSGRendererInterface::OpenGL);
    QGuiApplication app(argc, argv);
    std::setlocale(LC_NUMERIC, "C");
    qmlRegisterType<MpvObject>("Anuvox", 1, 0, "MpvObject");
    QQmlApplicationEngine engine;
    engine.rootContext()->setContextProperty("mediaPath", QString::fromLocal8Bit(argv[2]));
    engine.load(QUrl::fromLocalFile(QString::fromLocal8Bit(argv[1])));
    auto *win = qobject_cast<QQuickWindow *>(engine.rootObjects().value(0));
    if (!win) return 1;
    double run_s = atof(argv[3]);
    QString shot = QString::fromLocal8Bit(argv[4]);
    QString label = argc > 5 ? argv[5] : "";
    auto *video = win->findChild<MpvObject *>("video");
    std::vector<double> dts;
    QElapsedTimer clock; clock.start();
    qint64 last = 0;
    QObject::connect(win, &QQuickWindow::frameSwapped, win, [&]() {
        qint64 now = clock.nsecsElapsed();
        if (now > 1'000'000'000LL) dts.push_back((now - last) / 1e6);
        last = now;
        if (video && video->rc) mpv_render_context_report_swap(video->rc);
    }, Qt::DirectConnection);
    if (shot != "-") QTimer::singleShot(8000, win, [&]() { win->grabWindow().save(shot); });
    auto *sampler = new QTimer(win);
    QObject::connect(sampler, &QTimer::timeout, win, [&]() {
        fprintf(stderr, "t=%.0fs drops=%lld\n", clock.elapsed() / 1000.0, (long long)video->prop("frame-drop-count"));
    });
    sampler->start(5000);
    QTimer::singleShot(int(run_s * 1000), win, [&]() {
        std::vector<double> d = dts; std::sort(d.begin(), d.end());
        size_t n = std::max<size_t>(d.size(), 1);
        auto pct = [&](double p) { return d.empty() ? 0.0 : d[size_t((n - 1) * p)]; };
        long over = std::count_if(d.begin(), d.end(), [](double x) { return x > 25.0; });
        double fps = 0; mpv_get_property(video->mpv, "estimated-vf-fps", MPV_FORMAT_DOUBLE, &fps);
        printf("{\"toolkit\":\"qt-quick-gl\",\"label\":\"%s\",\"ui_frames\":%zu,\"ui_fps\":%.1f,\"ui_dt_ms_median\":%.2f,\"ui_dt_ms_p95\":%.2f,\"ui_dt_ms_max\":%.2f,\"ui_frames_over_25ms\":%ld,\"mpv_renders\":%d,\"frame_drop_count\":%lld,\"decoder_frame_drop_count\":%lld,\"vo_delayed_frame_count\":%lld,\"estimated_vf_fps\":%.2f,\"hwdec\":\"%s\"}\n",
               label.toUtf8().constData(), d.size(), d.size() / run_s, pct(0.5), pct(0.95), d.empty() ? 0.0 : d.back(), over, video->renders,
               (long long)video->prop("frame-drop-count"), (long long)video->prop("decoder-frame-drop-count"), (long long)video->prop("vo-delayed-frame-count"),
               fps, video->sprop("hwdec-current").toUtf8().constData());
        fflush(stdout);
        std::_Exit(0);
    });
    return app.exec();
}
#include "main.moc"
