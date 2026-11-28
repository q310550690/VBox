package android.media;

import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;

/**
 * MediaDrm stub —— DRM 会话（部分源在 init 阶段无条件下创建；桌面无 DRM 后端，
 * 全部返回空值/空字节，让调用方走"DRM 不可用"分支而不是 NoClassDefFoundError）。
 */
public class MediaDrm {

    public static final int KEY_TYPE_STREAMING = 1;
    public static final int KEY_TYPE_OFFLINE = 2;
    public static final int KEY_TYPE_RELEASE = 3;

    public MediaDrm(UUID uuid) throws Exception { }

    public byte[] getPropertyByteArray(String propertyName) { return new byte[0]; }

    public void setPropertyByteArray(String propertyName, byte[] value) { }

    public String getPropertyString(String propertyName) { return ""; }

    public void setPropertyString(String propertyName, String value) { }

    public byte[] openSession() { return new byte[0]; }

    public byte[] openSession(int sessionId) { return new byte[0]; }

    public void closeSession(byte[] sessionId) { }

    public KeyRequest getKeyRequest(byte[] scope, byte[] initData, String mimeType, int keyType,
                                    HashMap<String, String> optionalParameters) {
        return new KeyRequest();
    }

    public byte[] provideKeyResponse(byte[] scope, byte[] response) { return new byte[0]; }

    public void restoreKeys(byte[] sessionId, byte[] keySetId) { }

    public Map<String, String> queryKeyStatus(byte[] sessionId) { return new HashMap<>(); }

    public List<byte[]> getSecureStops() { return new java.util.ArrayList<>(); }

    public void releaseSecureStops(byte[] secureStops) { }

    public ProvisionRequest getProvisionRequest(String defaultUrl, String certType) {
        return new ProvisionRequest();
    }

    public void provideProvisionResponse(byte[] response) { }

    public void release() { }

    public boolean requiresSecureDecoderComponent(String mime) { return false; }

    public static final class KeyRequest {
        public byte[] getData() { return new byte[0]; }

        public String getDefaultUrl() { return ""; }

        public int getRequestType() { return 0; }
    }

    public static final class ProvisionRequest {
        public byte[] getData() { return new byte[0]; }

        public String getDefaultUrl() { return ""; }
    }
}
