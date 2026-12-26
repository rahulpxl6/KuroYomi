package androidx.preference;

public class ListPreference extends Preference {
    private CharSequence[] entries = new CharSequence[0], entryValues = new CharSequence[0];
    private String value;

    public ListPreference(android.content.Context context) {}
    public CharSequence[] getEntries() { return entries != null ? entries : new CharSequence[0]; }
    public void setEntries(CharSequence[] entries) { this.entries = entries != null ? entries : new CharSequence[0]; }
    public CharSequence[] getEntryValues() { return entryValues != null ? entryValues : new CharSequence[0]; }
    public void setEntryValues(CharSequence[] values) { this.entryValues = values != null ? values : new CharSequence[0]; }
    public int findIndexOfValue(String v) {
        if (v == null || entryValues == null) return -1;
        for (int i = 0; i < entryValues.length; i++) {
            CharSequence ev = entryValues[i];
            if (ev != null && ev.toString().equals(v)) return i;
        }
        return -1;
    }
    public void setValueIndex(int i) {
        if (entryValues != null && i >= 0 && i < entryValues.length && entryValues[i] != null) {
            value = entryValues[i].toString();
        }
    }
    public String getValue() { return value; }
    public void setValue(String value) { this.value = value; }
}
