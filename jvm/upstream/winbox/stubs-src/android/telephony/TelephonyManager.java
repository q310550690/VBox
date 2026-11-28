package android.telephony;

import android.content.Context;

/** TelephonyManager stub —— 少数源会读设备标识做埋点；桌面返回空串。 */
public class TelephonyManager {

    public static final int PHONE_TYPE_NONE = 0;
    public static final int PHONE_TYPE_GSM = 1;
    public static final int PHONE_TYPE_CDMA = 2;
    public static final int PHONE_TYPE_SIP = 3;
    public static final int SIM_STATE_UNKNOWN = 0;
    public static final int SIM_STATE_ABSENT = 1;
    public static final int SIM_STATE_READY = 5;

    public TelephonyManager() { }

    public TelephonyManager(Context context) { }

    public String getDeviceId() { return ""; }

    public String getDeviceId(int slotIndex) { return ""; }

    public String getImei() { return ""; }

    public String getMeid() { return ""; }

    public String getSubscriberId() { return ""; }

    public String getSimSerialNumber() { return ""; }

    public String getLine1Number() { return ""; }

    public String getNetworkOperatorName() { return ""; }

    public String getNetworkOperator() { return ""; }

    public String getNetworkCountryIso() { return ""; }

    public String getSimOperatorName() { return ""; }

    public String getSimCountryIso() { return ""; }

    public int getPhoneType() { return PHONE_TYPE_NONE; }

    public int getSimState() { return SIM_STATE_READY; }

    public boolean isNetworkRoaming() { return false; }

    public String getSimOperator() { return ""; }
}
