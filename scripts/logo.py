"""Draw the GodCode logo: a white </> centred on a black rounded square.

Writes assets/logo.png, assets/favicon.png and assets/icon.ico. Run from the repository.
"""
from PIL import Image, ImageDraw

SUPER = 4  # drawn larger, then scaled down, for smooth edges
RADIUS = 22  # corner radius, in hundredths of the side
SCALE = 0.72  # size of the symbol against the first drawing


def draw(size: int) -> Image.Image:
    big = size * SUPER
    image = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    pen = ImageDraw.Draw(image)
    unit = big / 100
    pen.rounded_rectangle((0, 0, big - 1, big - 1), radius=RADIUS * unit, fill="black")
    width = round(7.5 * SCALE * unit)

    def line(points):
        scaled = [((50 + (x - 50) * SCALE) * unit, (50 + (y - 50) * SCALE) * unit) for x, y in points]
        pen.line(scaled, fill="white", width=width, joint="curve")
        # Round caps: PIL draws butt ends.
        for x, y in (scaled[0], scaled[-1]):
            r = width / 2
            pen.ellipse((x - r, y - r, x + r, y + r), fill="white")

    line([(33, 33), (16, 50), (33, 67)])  # <
    line([(67, 33), (84, 50), (67, 67)])  # >
    line([(56, 28), (44, 72)])  # /
    return image.resize((size, size), Image.LANCZOS)


draw(512).save("assets/logo.png")
draw(64).save("assets/favicon.png")
draw(256).save(
    "assets/icon.ico",
    sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
)
print("wrote assets/logo.png, assets/favicon.png, assets/icon.ico")
