package app.staffboard.mobile;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Environment;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import android.webkit.MimeTypeMap;
import java.io.File;
import java.io.FileNotFoundException;
import java.util.Locale;

/** Lends a downloaded file, only to be read, to the app that opens it. Android 10 and later need none. */
public final class Lent extends ContentProvider {
    static Uri of(Context c, String name) {
        return new Uri.Builder().scheme("content").authority(c.getPackageName() + ".lent").appendPath(name).build();
    }

    /** A file in the folder of downloads, and nothing else. */
    private File file(Uri u) throws FileNotFoundException {
        String name = u.getPathSegments().size() == 1 ? u.getLastPathSegment() : null;
        File dir = getContext().getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS);
        if (name == null || dir == null || name.contains("/") || name.contains("\\") || name.startsWith(".")) throw new FileNotFoundException();
        File f = new File(dir, name);
        if (!f.isFile()) throw new FileNotFoundException();
        return f;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri u, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) throw new FileNotFoundException("only to be read");
        return ParcelFileDescriptor.open(file(u), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Cursor query(Uri u, String[] what, String where, String[] with, String order) {
        MatrixCursor c = new MatrixCursor(new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE});
        try {
            File f = file(u);
            c.addRow(new Object[] {f.getName(), f.length()});
        } catch (FileNotFoundException e) {
            // An empty answer.
        }
        return c;
    }

    @Override
    public String getType(Uri u) {
        String name = String.valueOf(u.getLastPathSegment()), kind = MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substring(name.lastIndexOf('.') + 1).toLowerCase(Locale.ROOT));
        return kind == null ? "application/octet-stream" : kind;
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public Uri insert(Uri u, ContentValues v) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int delete(Uri u, String where, String[] with) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int update(Uri u, ContentValues v, String where, String[] with) {
        throw new UnsupportedOperationException();
    }
}
