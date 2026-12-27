package android.content;

import java.util.HashMap;
import java.util.Map;

/**
 * Minimal host-side Intent implementation used only by AndroidLayerTests.
 * It shadows android.jar's stub-only Intent at test runtime so validation
 * logic can be exercised with real action/extras state.
 */
public class Intent {
    private String action;
    private final Map<String, String> extras = new HashMap<String, String>();

    public Intent() {}

    public Intent(String action) {
        this.action = action;
    }

    public Intent setAction(String action) {
        this.action = action;
        return this;
    }

    public String getAction() {
        return action;
    }

    public Intent putExtra(String name, String value) {
        extras.put(name, value);
        return this;
    }

    public String getStringExtra(String name) {
        return extras.get(name);
    }

    public void removeExtra(String name) {
        extras.remove(name);
    }
}
