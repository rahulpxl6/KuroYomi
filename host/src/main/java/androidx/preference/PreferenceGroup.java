package androidx.preference;

import java.util.ArrayList;
import java.util.List;

public abstract class PreferenceGroup extends Preference {
    private final List<Preference> preferences = new ArrayList<>();

    public PreferenceGroup() {}
    public PreferenceGroup(android.content.Context context) {}

    public boolean addPreference(Preference preference) {
        if (preference == null) return false;
        return preferences.add(preference);
    }

    public boolean removePreference(Preference preference) {
        return preferences.remove(preference);
    }

    public void removeAll() {
        preferences.clear();
    }

    public int getPreferenceCount() {
        return preferences.size();
    }

    public Preference getPreference(int index) {
        return preferences.get(index);
    }

    public List<Preference> hostPreferences() {
        return preferences;
    }
}
