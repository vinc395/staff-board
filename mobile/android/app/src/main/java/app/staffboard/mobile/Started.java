package app.staffboard.mobile;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/** After the phone was started, or the app updated: listen for notifications again. */
public final class Started extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        PushService.see(context);
    }
}
