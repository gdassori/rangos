/*
 * T09.4 test-only EFI application. The firmware must return the actual
 * EFI_ACCESS_DENIED status from LoadImage (OVMF refuses to load the
 * image), not merely fail to boot.
 * Set a volatile proof variable only after that result, then start the
 * signed copy of the exact same UKI from the same ESP.
 */
#include <efi.h>
#include <efilib.h>

EFI_STATUS efi_main(EFI_HANDLE image, EFI_SYSTEM_TABLE *table)
{
    EFI_LOADED_IMAGE *self = NULL;
    EFI_DEVICE_PATH *path;
    EFI_HANDLE child = NULL;
    EFI_STATUS status;
    EFI_GUID proof_guid = { 0x084b331e, 0x93d2, 0x45e6,
                            { 0xb9, 0x13, 0xa2, 0x92, 0x2d, 0x6a, 0x1e, 0xd4 } };
    UINT8 rejected = 1;

    InitializeLib(image, table);
    status = uefi_call_wrapper(BS->HandleProtocol, 3, image,
                               &LoadedImageProtocol, (VOID **)&self);
    if (EFI_ERROR(status))
        return status;

    path = FileDevicePath(self->DeviceHandle, L"\\EFI\\test\\unsigned.efi");
    if (path == NULL)
        return EFI_OUT_OF_RESOURCES;
    status = uefi_call_wrapper(BS->LoadImage, 6, FALSE, image, path,
                               NULL, 0, &child);
    FreePool(path);
    if (child != NULL)
        uefi_call_wrapper(BS->UnloadImage, 1, child);
    if (status != EFI_ACCESS_DENIED) {
        Print(L"T09.4: unsigned LoadImage returned %r, expected EFI_ACCESS_DENIED\r\n",
              status);
        return EFI_ABORTED;
    }

    child = NULL;
    path = FileDevicePath(self->DeviceHandle, L"\\EFI\\test\\signed.efi");
    if (path == NULL)
        return EFI_OUT_OF_RESOURCES;
    status = uefi_call_wrapper(BS->LoadImage, 6, FALSE, image, path,
                               NULL, 0, &child);
    FreePool(path);
    if (EFI_ERROR(status))
        return status;

    status = uefi_call_wrapper(RT->SetVariable, 5, L"T094UnsignedRejected",
                               &proof_guid, EFI_VARIABLE_BOOTSERVICE_ACCESS |
                               EFI_VARIABLE_RUNTIME_ACCESS, sizeof(rejected),
                               &rejected);
    if (EFI_ERROR(status))
        return status;
    return uefi_call_wrapper(BS->StartImage, 3, child, NULL, NULL);
}
