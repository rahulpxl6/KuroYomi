package android.widget;

public class EditText extends TextView {
    private int selStart, selEnd;
    public EditText() {}
    public EditText(android.content.Context context) { super(context); }
    private int clampIndex(int idx) { return Math.max(0, Math.min(idx, length())); }
    @Override public void setText(CharSequence s) { super.setText(s); selStart = selEnd = length(); }
    public void selectAll() { selStart = 0; selEnd = length(); }
    public void setSelection(int index) { selStart = selEnd = clampIndex(index); }
    public void setSelection(int start, int stop) { selStart = clampIndex(start); selEnd = clampIndex(stop); }
    public int getSelectionStart() { return selStart; }
    public int getSelectionEnd() { return selEnd; }
}
