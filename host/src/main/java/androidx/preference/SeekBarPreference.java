package androidx.preference;

public class SeekBarPreference extends Preference {
    private int min = 0;
    private int max = 100;
    private int seekBarIncrement = 1;
    private int value = 0;
    private boolean showSeekBarValue = false;
    private boolean adjustable = true;
    private boolean updatesContinuously = false;

    public SeekBarPreference(android.content.Context context) {}

    public int getMin() { return min; }
    public void setMin(int min) {
        this.min = min;
        if (max < min) max = min;
        if (value < this.min) value = this.min;
    }

    public int getMax() { return max; }
    public void setMax(int max) {
        this.max = max;
        if (min > max) min = max;
        if (value > this.max) value = this.max;
    }

    public int getSeekBarIncrement() { return seekBarIncrement; }
    public void setSeekBarIncrement(int increment) {
        this.seekBarIncrement = Math.max(0, increment);
    }

    public int getValue() { return value; }
    public void setValue(int value) {
        this.value = Math.max(min, Math.min(max, value));
    }

    public boolean getShowSeekBarValue() { return showSeekBarValue; }
    public void setShowSeekBarValue(boolean show) { this.showSeekBarValue = show; }

    public boolean isAdjustable() { return adjustable; }
    public void setAdjustable(boolean adjustable) { this.adjustable = adjustable; }

    public boolean getUpdatesContinuously() { return updatesContinuously; }
    public void setUpdatesContinuously(boolean continuous) { this.updatesContinuously = continuous; }
}
