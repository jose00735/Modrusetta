package dev.modrusetta.fixture;

/** Logic with no Minecraft types, so a converter can translate it. */
public final class Glyphs {
    private Glyphs() {}

    public static int next(int tick) {
        return tick >= 1200 ? 0 : tick + 1;
    }

    public static String line(int tick) {
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < 3; i++) {
            out.append((char) ('a' + (tick + i) % 26));
        }
        return out.toString();
    }
}
