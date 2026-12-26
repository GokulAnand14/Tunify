"""
Manim CE scene rendering Tunify's local-first audio & cache signal pipeline
into a crisp 1920x1080 60fps video in Archival Noir (#16181e) + Signal Crimson (#eb3223) + Studio Paper (#e5dec9).
"""
from manim import *

config.pixel_width = 1920
config.pixel_height = 1080
config.frame_rate = 60
config.background_color = "#121316"

PAPER = "#e5dec9"
CRIMSON = "#eb3223"
OK_GREEN = "#22c55e"
SURFACE = "#181a1f"
BORDER = "#353944"
MUTED = "#8a909b"


class TunifySignalPipeline(Scene):
    def construct(self):
        # Subtle archival technical grid
        grid = NumberPlane(
            x_range=[-8, 8, 1],
            y_range=[-4.5, 4.5, 1],
            background_line_style={
                "stroke_color": "#262932",
                "stroke_width": 1,
                "stroke_opacity": 0.45,
            },
            axis_config={"stroke_opacity": 0},
        )
        self.add(grid)

        # Header eyebrow + title
        eyebrow = Text("SIGNAL PIPELINE  //  RUST + SYMPHONIA + RODIO", font="Consolas", font_size=22, color=CRIMSON)
        eyebrow.to_edge(UP, buff=0.55)
        title = Text("ZERO ADS.  LOCAL-FIRST CACHE.", font="Bahnschrift", font_size=46, weight=BOLD, color=PAPER)
        title.next_to(eyebrow, DOWN, buff=0.18)
        self.play(FadeIn(eyebrow, shift=UP * 0.15), Write(title), run_time=0.65)

        def make_node(idx_str: str, name: str, sub: str, accent: str, x_pos: float):
            box = RoundedRectangle(
                corner_radius=0.18,
                width=3.65,
                height=2.45,
                fill_color=SURFACE,
                fill_opacity=0.96,
                stroke_color=accent,
                stroke_width=4,
            )
            tag = Text(idx_str, font="Consolas", font_size=19, color=accent)
            heading = Text(name, font="Bahnschrift", font_size=30, weight=BOLD, color=PAPER)
            detail = Text(sub, font="Consolas", font_size=18, color=MUTED, line_spacing=1.25)
            content = VGroup(tag, heading, detail).arrange(DOWN, aligned_edge=LEFT, buff=0.18)
            content.move_to(box.get_center())
            # Ensure generous left/right inner margin inside box
            if content.width > 3.1:
                content.scale_to_fit_width(3.1)
            grp = VGroup(box, content)
            grp.move_to([x_pos, 0.25, 0])
            return grp

        n1 = make_node("01 // RESOLVE", "tunify-yt", "rustypipe + SABR\nSponsorBlock skip", MUTED, -4.85)
        n2 = make_node("02 // PROXY", "127.0.0.1", "HTTP range proxy\nLocal disk cache", CRIMSON, 0.0)
        n3 = make_node("03 // ENGINE", "tunify-audio", "symphonia + rodio\n48kHz native out", OK_GREEN, 4.85)

        # Connector lines (thick >= 8px equivalent in 1080p)
        l12 = Line(n1[0].get_right(), n2[0].get_left(), color=CRIMSON, stroke_width=6)
        l23 = Line(n2[0].get_right(), n3[0].get_left(), color=OK_GREEN, stroke_width=6)

        self.play(
            LaggedStart(
                FadeIn(n1, shift=UP * 0.25),
                FadeIn(n2, shift=UP * 0.25),
                FadeIn(n3, shift=UP * 0.25),
                lag_ratio=0.18,
            ),
            run_time=1.0,
        )
        self.play(Create(l12), Create(l23), run_time=0.55)

        # Animated signal packets moving through pipeline
        pkt1 = Dot(radius=0.11, color=CRIMSON).move_to(l12.get_start())
        pkt2 = Dot(radius=0.11, color=OK_GREEN).move_to(l23.get_start())
        self.play(
            MoveAlongPath(pkt1, l12, rate_func=smooth),
            MoveAlongPath(pkt2, l23, rate_func=smooth),
            run_time=0.85,
        )
        self.play(FadeOut(pkt1), FadeOut(pkt2), run_time=0.2)

        # Bottom support strip: SQLite + LRCLIB + NIM AI
        chips = VGroup()
        chip_specs = [
            ("SQLITE LIBRARY", "Playlists · History · Export", PAPER),
            ("LRCLIB SYNC", "Time-synced LRC · Cached", PAPER),
            ("OPT-IN NIM AI", "Off by default · BYOK", CRIMSON),
        ]
        for label, sub, col in chip_specs:
            r = RoundedRectangle(
                corner_radius=0.12,
                width=4.0,
                height=1.05,
                fill_color="#1b1e25",
                fill_opacity=0.95,
                stroke_color=BORDER,
                stroke_width=3,
            )
            t1 = Text(label, font="Consolas", font_size=20, weight=BOLD, color=col)
            t2 = Text(sub, font="Consolas", font_size=17, color=MUTED)
            t1.move_to(r.get_center() + UP * 0.18)
            t2.move_to(r.get_center() + DOWN * 0.18)
            chips.add(VGroup(r, t1, t2))
        chips.arrange(RIGHT, buff=0.45).to_edge(DOWN, buff=0.8)

        # Sine waveform pulse along bottom edge
        wave = FunctionGraph(
            lambda x: 0.22 * np.sin(3.4 * x) * np.exp(-0.08 * x * x),
            x_range=[-6.5, 6.5],
            color=CRIMSON,
            stroke_width=4,
        ).move_to([0, -1.6, 0])

        self.play(
            Create(wave),
            LaggedStart(*[FadeIn(c, shift=UP * 0.18) for c in chips], lag_ratio=0.15),
            run_time=1.0,
        )
        # Hold crisp readable state for 1.8s
        self.wait(1.8)
