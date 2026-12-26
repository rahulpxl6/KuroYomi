package android.text;

import org.jsoup.Jsoup;
import org.jsoup.nodes.Document;
import org.jsoup.nodes.Entities;
import org.jsoup.nodes.Node;
import org.jsoup.nodes.TextNode;

/** fromHtml gives the text with line breaks where blocks and <br> were (wholeText turns <br> into one). Styling is dropped. */
public class Html {
    public static final int FROM_HTML_MODE_LEGACY = 0, FROM_HTML_MODE_COMPACT = 63;

    public static Spanned fromHtml(String source, int flags) {
        Document doc = Jsoup.parse(source == null ? "" : source);
        doc.outputSettings().prettyPrint(false);
        String blockSel = "p, div, li, h1, h2, h3, h4, h5, h6, blockquote, tr";
        // Strip formatting-only whitespace nodes immediately between block tags so "<p>a</p>\n<p>b</p>" matches "<p>a</p><p>b</p>".
        for (var el : doc.select(blockSel)) {
            Node next = el.nextSibling();
            if (next instanceof TextNode tn && tn.getWholeText().isBlank()) {
                tn.remove();
            }
            el.after("\n");
        }
        String text = doc.body().wholeText().replace("\r\n", "\n").replace('\r', '\n');
        text = text.replaceAll("[ \\t]*\\n[ \\t]*", "\n").replaceAll("\n{3,}", "\n\n").strip();
        return new SpannableString(text);
    }

    public static Spanned fromHtml(String source) { return fromHtml(source, FROM_HTML_MODE_LEGACY); }
    public static String escapeHtml(CharSequence text) { return text == null ? "" : Entities.escape(text.toString()); }
    public static String toHtml(Spanned text, int option) { return escapeHtml(text); }
}
