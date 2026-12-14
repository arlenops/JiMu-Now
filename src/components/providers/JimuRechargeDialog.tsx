import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import QRCode from "qrcode";
import { useQuery } from "@tanstack/react-query";
import {
  AlertCircle,
  CheckCircle2,
  ExternalLink,
  Loader2,
  QrCode,
  RotateCw,
  Wallet,
} from "lucide-react";
import { toast } from "@/lib/toast";
import {
  jimuAccountApi,
  settingsApi,
  type JimuPaymentCheckoutInfo,
  type JimuPaymentMethod,
  type JimuPaymentOrder,
  type JimuPaymentOrderStatus,
} from "@/lib/api";
import { extractErrorMessage } from "@/utils/errorUtils";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { cn } from "@/lib/utils";

const JIMU_PURCHASE_URL = "https://api.jimu88.com/purchase";
const QUICK_AMOUNTS = [10, 20, 50, 100, 200, 500] as const;

const CURRENCY_SYMBOLS: Record<string, string> = {
  CNY: "¥",
  RMB: "¥",
  USD: "$",
  EUR: "€",
  GBP: "£",
  HKD: "HK$",
  JPY: "¥",
};

function round2(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.round((value + Number.EPSILON) * 100) / 100;
}

export function formatPaymentCurrency(
  amount: number,
  currency = "CNY",
): string {
  const code = (currency || "CNY").trim().toUpperCase();
  const symbol = CURRENCY_SYMBOLS[code] ?? `${code} `;
  const safe = Number.isFinite(amount) ? amount : 0;
  return `${symbol}${safe.toFixed(2)}`;
}

export function isPaidOrderStatus(status?: string | null): boolean {
  const normalized = (status || "").trim().toUpperCase();
  return (
    normalized === "COMPLETED" ||
    normalized === "PAID" ||
    normalized === "RECHARGING"
  );
}

export function isTerminalFailedOrderStatus(status?: string | null): boolean {
  const normalized = (status || "").trim().toUpperCase();
  return (
    normalized === "EXPIRED" ||
    normalized === "CANCELLED" ||
    normalized === "FAILED"
  );
}

export interface RechargePreview {
  validAmount: number;
  payBase: number;
  feeRate: number;
  feeAmount: number;
  totalPayAmount: number;
  baseCreditedUsd: number;
  bonusUsd: number;
  totalCreditedUsd: number;
  bonusPercent: number;
  bonusMode: "bonus" | "discount";
}

export function calculateRechargePreview(
  amount: number,
  checkoutInfo?: JimuPaymentCheckoutInfo | null,
  method?: JimuPaymentMethod | null,
): RechargePreview {
  const validAmount =
    Number.isFinite(amount) && amount > 0 ? round2(amount) : 0;
  const multiplier =
    checkoutInfo?.balanceRechargeMultiplier &&
    checkoutInfo.balanceRechargeMultiplier > 0
      ? checkoutInfo.balanceRechargeMultiplier
      : 1;
  const bonusMode =
    checkoutInfo?.rechargeBonusMode === "discount" ? "discount" : "bonus";
  const tiers = checkoutInfo?.rechargeBonusTiers ?? [];

  let matchedTier: { minAmount: number; bonusPercent: number } | null = null;
  for (const tier of tiers) {
    if (
      validAmount + 1e-9 >= tier.minAmount &&
      tier.bonusPercent > 0 &&
      (!matchedTier || tier.minAmount >= matchedTier.minAmount)
    ) {
      matchedTier = tier;
    }
  }

  const baseCreditedUsd = round2(validAmount * multiplier);
  let payBase = validAmount;
  let bonusUsd = 0;
  let totalCreditedUsd = baseCreditedUsd;
  let bonusPercent = 0;

  if (matchedTier) {
    bonusPercent = matchedTier.bonusPercent;
    if (bonusMode === "discount" && matchedTier.bonusPercent < 100) {
      payBase = round2((validAmount * (100 - matchedTier.bonusPercent)) / 100);
      const creditedFromPay = round2(payBase * multiplier);
      bonusUsd = Math.max(0, round2(baseCreditedUsd - creditedFromPay));
    } else {
      bonusUsd = round2((baseCreditedUsd * matchedTier.bonusPercent) / 100);
      totalCreditedUsd = round2(baseCreditedUsd + bonusUsd);
    }
  }

  const feeRate =
    method && method.feeRate > 0
      ? method.feeRate
      : checkoutInfo?.rechargeFeeRate && checkoutInfo.rechargeFeeRate > 0
        ? checkoutInfo.rechargeFeeRate
        : 0;
  const feeAmount =
    feeRate > 0 && payBase > 0
      ? Math.ceil(((payBase * feeRate) / 100) * 100) / 100
      : 0;

  return {
    validAmount,
    payBase,
    feeRate,
    feeAmount,
    totalPayAmount: round2(payBase + feeAmount),
    baseCreditedUsd,
    bonusUsd,
    totalCreditedUsd,
    bonusPercent,
    bonusMode,
  };
}

function QrCodeSvg({ value, size = 208 }: { value: string; size?: number }) {
  const trimmed = value.trim();
  const pathData = useMemo(() => {
    if (!trimmed || /^data:image\//i.test(trimmed)) {
      return null;
    }
    try {
      const qr = QRCode.create(trimmed, { errorCorrectionLevel: "M" });
      const modules = qr.modules;
      const moduleCount = modules.size;
      const parts: string[] = [];
      for (let row = 0; row < moduleCount; row += 1) {
        for (let col = 0; col < moduleCount; col += 1) {
          if (modules.get(row, col)) {
            parts.push(`M${col},${row}h1v1h-1z`);
          }
        }
      }
      return {
        moduleCount,
        d: parts.join(""),
      };
    } catch {
      return null;
    }
  }, [trimmed]);

  if (/^data:image\//i.test(trimmed)) {
    return (
      <img
        src={trimmed}
        alt="支付二维码"
        width={size}
        height={size}
        className="block rounded-[8px]"
      />
    );
  }

  if (!pathData) {
    return (
      <div className="flex h-[208px] w-[208px] items-center justify-center rounded-[10px] border border-border bg-subtle text-[12px] text-fg-3">
        二维码生成失败，请改用浏览器打开支付页
      </div>
    );
  }

  const margin = 2;
  const total = pathData.moduleCount + margin * 2;
  return (
    <svg
      role="img"
      aria-label="支付二维码"
      width={size}
      height={size}
      viewBox={`${-margin} ${-margin} ${total} ${total}`}
      shapeRendering="crispEdges"
      className="block rounded-[8px] bg-white"
    >
      <rect
        x={-margin}
        y={-margin}
        width={total}
        height={total}
        fill="#FFFFFF"
      />
      <path d={pathData.d} fill="#18181B" />
    </svg>
  );
}

function formatCountdown(seconds: number): string {
  const safe = Math.max(0, seconds);
  const mins = Math.floor(safe / 60);
  const secs = safe % 60;
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

function computeInitialRemainingSeconds(expiresAt?: string | null): number {
  if (!expiresAt) return 30 * 60;
  const parsed = Date.parse(expiresAt);
  if (!Number.isFinite(parsed)) return 30 * 60;
  return Math.max(0, Math.floor((parsed - Date.now()) / 1000));
}

function pickDefaultMethod(methods: JimuPaymentMethod[]): string {
  const available = methods.filter((m) => m.available);
  const alipay = available.find((m) => m.type === "alipay");
  return alipay?.type ?? available[0]?.type ?? "";
}

type RechargeViewState = "form" | "paying" | "paid" | "failed";

export interface JimuRechargeDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  currentBalanceText: string;
  onPaid: () => void | Promise<unknown>;
}

export function JimuRechargeDialog({
  open,
  onOpenChange,
  currentBalanceText,
  onPaid,
}: JimuRechargeDialogProps) {
  const [viewState, setViewState] = useState<RechargeViewState>("form");
  const [amountInput, setAmountInput] = useState("50");
  const [selectedType, setSelectedType] = useState<string>("");
  const [formError, setFormError] = useState<string | null>(null);
  const [isSubmitting, setIsSubmitting] = useState(false);

  const [activeOrder, setActiveOrder] = useState<JimuPaymentOrder | null>(null);
  const [remainingSeconds, setRemainingSeconds] = useState(0);
  const [isVerifying, setIsVerifying] = useState(false);
  const [isCancelling, setIsCancelling] = useState(false);
  const [payingHint, setPayingHint] = useState<string | null>(null);
  const [paidStatus, setPaidStatus] = useState<JimuPaymentOrderStatus | null>(
    null,
  );
  const [failedReason, setFailedReason] = useState("");

  const pollingRef = useRef(false);
  const pollCountRef = useRef(0);

  const {
    data: checkoutInfo,
    isLoading: isLoadingCheckout,
    isFetching: isFetchingCheckout,
    error: checkoutError,
    refetch: refetchCheckout,
  } = useQuery({
    queryKey: ["jimu-payment-checkout-info"],
    queryFn: () => jimuAccountApi.getPaymentCheckoutInfo(),
    enabled: open,
    staleTime: 30_000,
    retry: 1,
  });

  const methods = checkoutInfo?.methods ?? [];
  const availableMethods = useMemo(
    () => methods.filter((m) => m.available),
    [methods],
  );

  useEffect(() => {
    if (!checkoutInfo) return;
    setSelectedType((prev) => {
      if (prev && availableMethods.some((m) => m.type === prev)) {
        return prev;
      }
      return pickDefaultMethod(methods);
    });
  }, [availableMethods, checkoutInfo, methods]);

  const selectedMethod = useMemo(
    () =>
      availableMethods.find((m) => m.type === selectedType) ??
      availableMethods[0] ??
      null,
    [availableMethods, selectedType],
  );

  const currency = selectedMethod?.currency || "CNY";
  const effectiveMin = useMemo(() => {
    const mins = [
      checkoutInfo?.globalMin ?? 0,
      selectedMethod?.singleMin ?? 0,
    ].filter((v) => v > 0);
    return mins.length > 0 ? Math.max(...mins) : 0;
  }, [checkoutInfo?.globalMin, selectedMethod?.singleMin]);

  const effectiveMax = useMemo(() => {
    const maxs = [
      checkoutInfo?.globalMax ?? 0,
      selectedMethod?.singleMax ?? 0,
    ].filter((v) => v > 0);
    return maxs.length > 0 ? Math.min(...maxs) : 0;
  }, [checkoutInfo?.globalMax, selectedMethod?.singleMax]);

  const parsedAmount = Number.parseFloat(amountInput);
  const preview = useMemo(
    () => calculateRechargePreview(parsedAmount, checkoutInfo, selectedMethod),
    [parsedAmount, checkoutInfo, selectedMethod],
  );

  const isAmountWithinLimits = useCallback(
    (value: number) => {
      if (!Number.isFinite(value) || value <= 0) return false;
      if (effectiveMin > 0 && value < effectiveMin) return false;
      if (effectiveMax > 0 && value > effectiveMax) return false;
      return true;
    },
    [effectiveMax, effectiveMin],
  );

  const markPaid = useCallback(
    (statusObj: JimuPaymentOrderStatus) => {
      setPaidStatus(statusObj);
      setViewState("paid");
      setPayingHint(null);
      void Promise.resolve(onPaid());
      toast.success("充值成功，余额已自动刷新", { closeButton: true });
    },
    [onPaid],
  );

  const handleOpenExternalPay = useCallback(async (url: string) => {
    try {
      await settingsApi.openExternal(url);
    } catch (error) {
      toast.error(extractErrorMessage(error) || "打开支付页面失败", {
        closeButton: true,
      });
    }
  }, []);

  // 支付倒计时（每秒递减）
  useEffect(() => {
    if (!open || viewState !== "paying" || !activeOrder) return;
    if (remainingSeconds <= 0) {
      setFailedReason("支付订单已超时过期，请重新发起充值。");
      setViewState("failed");
      return;
    }
    const timer = window.setTimeout(() => {
      setRemainingSeconds((prev) => Math.max(0, prev - 1));
    }, 1000);
    return () => window.clearTimeout(timer);
  }, [activeOrder, open, remainingSeconds, viewState]);

  // 自动轮询订单状态（每 3 秒一次，每第 3 次顺带主动 verify）
  useEffect(() => {
    if (!open || viewState !== "paying" || !activeOrder) return;
    let disposed = false;

    const pollOnce = async () => {
      if (disposed || pollingRef.current) return;
      pollingRef.current = true;
      pollCountRef.current += 1;
      try {
        let latest = await jimuAccountApi.getPaymentOrder(activeOrder.orderId);
        if (disposed) return;

        if (
          !isPaidOrderStatus(latest.status) &&
          !isTerminalFailedOrderStatus(latest.status) &&
          pollCountRef.current % 3 === 0 &&
          (latest.outTradeNo || activeOrder.outTradeNo)
        ) {
          const tradeNo = (
            latest.outTradeNo ||
            activeOrder.outTradeNo ||
            ""
          ).trim();
          if (tradeNo) {
            try {
              latest = await jimuAccountApi.verifyPaymentOrder(tradeNo);
            } catch {
              // 忽略单次 verify 异常，继续保留常规状态
            }
          }
        }
        if (disposed) return;

        if (isPaidOrderStatus(latest.status)) {
          markPaid(latest);
        } else if (isTerminalFailedOrderStatus(latest.status)) {
          setFailedReason(
            latest.status === "EXPIRED"
              ? "支付订单已过期，请重新发起充值。"
              : latest.status === "CANCELLED"
                ? "该充值订单已取消。"
                : "支付未能完成，请重试。",
          );
          setViewState("failed");
        }
      } catch {
        // 轮询网络波动时不中断用户当前支付，允许手动刷新或下次重试
      } finally {
        pollingRef.current = false;
      }
    };

    const interval = window.setInterval(() => {
      void pollOnce();
    }, 3000);
    return () => {
      disposed = true;
      window.clearInterval(interval);
    };
  }, [activeOrder, markPaid, open, viewState]);

  const resetDialogState = () => {
    setViewState("form");
    setFormError(null);
    setActiveOrder(null);
    setPaidStatus(null);
    setPayingHint(null);
    setFailedReason("");
    pollCountRef.current = 0;
  };

  const handleOpenChange = (nextOpen: boolean) => {
    if (!nextOpen) {
      resetDialogState();
    }
    onOpenChange(nextOpen);
  };

  const handleCreateOrder = async (e: React.FormEvent) => {
    e.preventDefault();
    setFormError(null);

    if (!selectedMethod) {
      setFormError("当前暂无可用的在线支付通道");
      return;
    }
    if (!Number.isFinite(parsedAmount) || parsedAmount <= 0) {
      setFormError("请输入有效的充值金额");
      return;
    }
    if (effectiveMin > 0 && parsedAmount < effectiveMin) {
      setFormError(
        `最低充值金额为 ${formatPaymentCurrency(effectiveMin, currency)}`,
      );
      return;
    }
    if (effectiveMax > 0 && parsedAmount > effectiveMax) {
      setFormError(
        `单笔最高充值金额为 ${formatPaymentCurrency(effectiveMax, currency)}`,
      );
      return;
    }

    setIsSubmitting(true);
    try {
      const order = await jimuAccountApi.createPaymentOrder(
        round2(parsedAmount),
        selectedMethod.type,
      );

      if (isPaidOrderStatus(order.status)) {
        markPaid({
          id: order.orderId,
          outTradeNo: order.outTradeNo,
          status: order.status,
          amount: order.amount,
          payAmount: order.payAmount,
          bonusAmount: 0,
          currency: order.currency,
          expiresAt: order.expiresAt,
        });
        return;
      }

      setActiveOrder(order);
      setRemainingSeconds(computeInitialRemainingSeconds(order.expiresAt));
      setPayingHint(null);
      pollCountRef.current = 0;
      setViewState("paying");

      if (order.requiresHostedWeb) {
        void handleOpenExternalPay(JIMU_PURCHASE_URL);
      } else {
        const mode = order.paymentMode.trim().toLowerCase();
        const isRedirect =
          ((mode === "redirect" || mode === "popup") &&
            Boolean(order.payUrl)) ||
          (!order.qrCode && Boolean(order.payUrl));
        if (isRedirect && order.payUrl) {
          void handleOpenExternalPay(order.payUrl);
        }
      }
    } catch (error) {
      setFormError(extractErrorMessage(error) || "创建充值订单失败");
    } finally {
      setIsSubmitting(false);
    }
  };

  const handleManualVerify = async () => {
    if (!activeOrder || isVerifying) return;
    setIsVerifying(true);
    setPayingHint(null);
    try {
      const tradeNo = (activeOrder.outTradeNo || "").trim();
      const statusRes = tradeNo
        ? await jimuAccountApi.verifyPaymentOrder(tradeNo)
        : await jimuAccountApi.getPaymentOrder(activeOrder.orderId);

      if (isPaidOrderStatus(statusRes.status)) {
        markPaid(statusRes);
      } else if (isTerminalFailedOrderStatus(statusRes.status)) {
        setFailedReason("该订单已过期或取消，请重新发起充值。");
        setViewState("failed");
      } else {
        setPayingHint("暂未检测到付款结果，请在支付完成后再试或等待几秒自动到账。");
      }
    } catch (error) {
      setPayingHint(extractErrorMessage(error) || "核验支付状态失败，请稍后重试");
    } finally {
      setIsVerifying(false);
    }
  };

  const handleCancelOrder = async () => {
    if (!activeOrder || isCancelling) return;
    setIsCancelling(true);
    try {
      await jimuAccountApi.cancelPaymentOrder(activeOrder.orderId);
      resetDialogState();
      toast.info("已取消该充值订单", { closeButton: true });
    } catch (error) {
      toast.error(extractErrorMessage(error) || "取消订单失败", {
        closeButton: true,
      });
    } finally {
      setIsCancelling(false);
    }
  };

  const isOrderQrMode = Boolean(
    activeOrder &&
      activeOrder.qrCode &&
      activeOrder.paymentMode !== "redirect" &&
      activeOrder.paymentMode !== "popup",
  );
  const payDisplayAmount =
    activeOrder?.payAmount ?? activeOrder?.amount ?? preview.totalPayAmount;
  const orderCurrency = activeOrder?.currency || currency;
  const isAlipayOrder = activeOrder?.paymentType === "alipay";

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent className="sm:max-w-[500px]">
        <DialogHeader className="border-b border-border/70 pb-4">
          <DialogTitle className="flex items-center gap-2">
            <Wallet className="h-4 w-4 text-fg-1" />
            JiMu-API 在线充值
          </DialogTitle>
          <DialogDescription>
            当前账户余额：
            <span className="font-semibold tabular-nums text-fg-1">
              {currentBalanceText}
            </span>
          </DialogDescription>
        </DialogHeader>

        {viewState === "form" && (
          <>
            {isLoadingCheckout ? (
              <div className="flex flex-auto min-h-0 items-center justify-center gap-2 px-6 py-8 text-[13px] text-fg-2">
                <Loader2 className="h-4 w-4 animate-spin" />
                正在读取支付通道与充值规则...
              </div>
            ) : checkoutError && !checkoutInfo ? (
              <>
                <div className="flex-auto min-h-0 space-y-3 overflow-y-auto px-6 py-4">
                  <p className="m-0 rounded-[10px] bg-danger-soft px-3 py-2 text-[13px] text-danger-text">
                    {extractErrorMessage(checkoutError) || "读取支付配置失败"}
                  </p>
                </div>
                <DialogFooter className="border-t border-border/70">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={isFetchingCheckout}
                    onClick={() => void refetchCheckout()}
                    className="gap-1.5"
                  >
                    <RotateCw
                      className={cn(
                        "h-3.5 w-3.5",
                        isFetchingCheckout && "animate-spin",
                      )}
                    />
                    重试
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    onClick={() => void handleOpenExternalPay(JIMU_PURCHASE_URL)}
                    className="gap-1.5 bg-inverse text-inverse-fg hover:bg-inverse-hover"
                  >
                    <ExternalLink className="h-3.5 w-3.5" />
                    前往官网充值
                  </Button>
                </DialogFooter>
              </>
            ) : checkoutInfo?.balanceDisabled || availableMethods.length === 0 ? (
              <>
                <div className="flex-auto min-h-0 overflow-y-auto px-6 py-4">
                  <div className="flex items-start gap-2.5 rounded-[12px] border border-border bg-subtle p-3.5 text-[13px] text-fg-2">
                    <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" />
                    <span>
                      {checkoutInfo?.balanceDisabled
                        ? "当前站点暂未开放余额在线充值，请前往官网查看套餐或充值入口。"
                        : "暂未检测到可用的在线支付通道，可前往官网网页端充值。"}
                    </span>
                  </div>
                </div>
                <DialogFooter className="border-t border-border/70">
                  <Button
                    type="button"
                    variant="outline"
                    onClick={() => handleOpenChange(false)}
                  >
                    关闭
                  </Button>
                  <Button
                    type="button"
                    onClick={() => void handleOpenExternalPay(JIMU_PURCHASE_URL)}
                    className="gap-1.5 bg-inverse text-inverse-fg hover:bg-inverse-hover"
                  >
                    <ExternalLink className="h-3.5 w-3.5" />
                    前往官网充值
                  </Button>
                </DialogFooter>
              </>
            ) : (
              <form
                noValidate
                onSubmit={(e) => void handleCreateOrder(e)}
                className="flex min-h-0 flex-auto flex-col"
              >
                <div className="flex-auto min-h-0 space-y-4 overflow-y-auto px-6 py-4">
                  {checkoutInfo?.rechargeBonusNotice && (
                    <div className="rounded-[10px] border border-sky-200 bg-sky-50 px-3 py-2 text-[12.5px] text-sky-900 dark:border-sky-800 dark:bg-sky-950 dark:text-sky-100">
                      {checkoutInfo.rechargeBonusNotice}
                    </div>
                  )}

                  <div className="space-y-2">
                    <div className="flex items-baseline justify-between gap-2">
                      <Label className="text-[12.5px]">选择充值金额</Label>
                      {(effectiveMin > 0 || effectiveMax > 0) && (
                        <span className="text-[11.5px] text-fg-3">
                          限额：
                          {effectiveMin > 0
                            ? formatPaymentCurrency(effectiveMin, currency)
                            : "不限"}
                          {" - "}
                          {effectiveMax > 0
                            ? formatPaymentCurrency(effectiveMax, currency)
                            : "不限"}
                        </span>
                      )}
                    </div>

                    <div className="grid grid-cols-3 gap-2">
                      {QUICK_AMOUNTS.map((amt) => {
                        const active =
                          Number.isFinite(parsedAmount) &&
                          Math.abs(parsedAmount - amt) < 1e-6;
                        const allowed = isAmountWithinLimits(amt);
                        const tierPreview = calculateRechargePreview(
                          amt,
                          checkoutInfo,
                          selectedMethod,
                        );
                        return (
                          <button
                            key={amt}
                            type="button"
                            disabled={!allowed || isSubmitting}
                            onClick={() => {
                              setAmountInput(String(amt));
                              setFormError(null);
                            }}
                            className={cn(
                              "relative flex h-11 items-center justify-center rounded-[10px] border text-[14px] font-semibold tabular-nums transition-colors disabled:cursor-not-allowed disabled:opacity-45",
                              active
                                ? "border-fg-1 bg-inverse text-inverse-fg"
                                : "border-border bg-surface text-fg-1 hover:bg-subtle",
                            )}
                          >
                            {formatPaymentCurrency(amt, currency).replace(
                              ".00",
                              "",
                            )}
                            {tierPreview.bonusPercent > 0 && (
                              <span className="absolute -right-1 -top-1.5 rounded bg-rose-600 px-1 py-[1px] text-[10px] font-bold leading-none text-white">
                                {tierPreview.bonusMode === "discount"
                                  ? `-${tierPreview.bonusPercent}%`
                                  : `+${tierPreview.bonusPercent}%`}
                              </span>
                            )}
                          </button>
                        );
                      })}
                    </div>

                    <div className="space-y-1 pt-1">
                      <Label
                        htmlFor="jimu-recharge-amount"
                        className="text-[12px] text-fg-2"
                      >
                        自定义金额（{currency}）
                      </Label>
                      <Input
                        id="jimu-recharge-amount"
                        type="number"
                        min="0.01"
                        step="0.01"
                        placeholder="输入充值金额"
                        value={amountInput}
                        onChange={(e) => {
                          setAmountInput(e.target.value);
                          setFormError(null);
                        }}
                        disabled={isSubmitting}
                        className="h-10 rounded-[10px] font-mono tabular-nums"
                      />
                    </div>
                  </div>

                  <div className="space-y-2">
                    <Label className="text-[12.5px]">支付方式</Label>
                    <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                      {availableMethods.map((method) => {
                        const selected = selectedMethod?.type === method.type;
                        return (
                          <button
                            key={method.type}
                            type="button"
                            onClick={() => {
                              setSelectedType(method.type);
                              setFormError(null);
                            }}
                            className={cn(
                              "flex items-center justify-between rounded-[10px] border px-3 py-2.5 text-left transition-colors",
                              selected
                                ? method.type === "alipay"
                                  ? "border-sky-500 bg-sky-50 text-sky-950 dark:border-sky-400 dark:bg-sky-950 dark:text-sky-100"
                                  : "border-fg-1 bg-subtle text-fg-1"
                                : "border-border bg-surface text-fg-1 hover:bg-subtle",
                            )}
                          >
                            <span className="text-[13.5px] font-semibold">
                              {method.displayName}
                            </span>
                            <span className="text-[11.5px] text-fg-3">
                              {method.feeRate > 0
                                ? `手续费 ${method.feeRate}%`
                                : "0 手续费"}
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  </div>

                  <div className="space-y-1.5 rounded-[12px] border border-border bg-subtle p-3.5 text-[13px]">
                    <div className="flex items-center justify-between">
                      <span className="text-fg-2">实付金额</span>
                      <span className="text-[16px] font-bold tabular-nums text-fg-1">
                        {formatPaymentCurrency(preview.totalPayAmount, currency)}
                      </span>
                    </div>
                    {preview.feeAmount > 0 && (
                      <div className="flex items-center justify-between text-[12px] text-fg-3">
                        <span>含通道手续费（{preview.feeRate}%）</span>
                        <span className="tabular-nums">
                          {formatPaymentCurrency(preview.feeAmount, currency)}
                        </span>
                      </div>
                    )}
                    <div className="flex items-center justify-between text-[12.5px]">
                      <span className="text-fg-2">预计到账额度</span>
                      <span className="font-semibold tabular-nums text-success-text">
                        ${preview.totalCreditedUsd.toFixed(2)}
                        {preview.bonusUsd > 0
                          ? `（含赠金 $${preview.bonusUsd.toFixed(2)}）`
                          : ""}
                      </span>
                    </div>
                  </div>

                  {formError && (
                    <p className="m-0 rounded-[10px] bg-danger-soft px-3 py-2 text-[13px] text-danger-text">
                      {formError}
                    </p>
                  )}
                </div>

                <DialogFooter className="border-t border-border/70">
                  <Button
                    type="button"
                    variant="outline"
                    disabled={isSubmitting}
                    onClick={() => handleOpenChange(false)}
                  >
                    取消
                  </Button>
                  <Button
                    type="submit"
                    disabled={isSubmitting || !selectedMethod}
                    className="gap-1.5 bg-inverse text-inverse-fg hover:bg-inverse-hover"
                  >
                    {isSubmitting && (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    )}
                    {selectedMethod
                      ? `${selectedMethod.displayName}立即充值`
                      : "立即充值"}
                  </Button>
                </DialogFooter>
              </form>
            )}
          </>
        )}

        {viewState === "paying" && activeOrder && (
          <>
            <div className="flex-auto min-h-0 space-y-4 overflow-y-auto px-6 py-4">
              <div className="flex flex-col items-center rounded-[14px] border border-border bg-subtle px-5 py-5 text-center">
                {isOrderQrMode && activeOrder.qrCode ? (
                  <>
                    <div className="mb-2 flex items-center gap-1.5 text-[14px] font-semibold text-fg-1">
                      <QrCode className="h-4 w-4 text-sky-600 dark:text-sky-400" />
                      {isAlipayOrder
                        ? "请使用支付宝扫一扫支付"
                        : activeOrder.paymentType === "wxpay"
                          ? "请使用微信扫一扫支付"
                          : "请扫码完成支付"}
                    </div>
                    <div className="rounded-[14px] border border-border bg-white p-3 shadow-sm">
                      <QrCodeSvg value={activeOrder.qrCode} size={204} />
                    </div>
                  </>
                ) : (
                  <div className="space-y-2 py-2">
                    <div className="text-[14px] font-semibold text-fg-1">
                      {activeOrder.requiresHostedWeb
                        ? "已在浏览器打开网页收银台"
                        : `已在浏览器打开${isAlipayOrder ? "支付宝" : ""}支付页`}
                    </div>
                    <p className="m-0 text-[12.5px] text-fg-3">
                      请在浏览器窗口中完成付款，支付后客户端将自动同步到账状态。
                    </p>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={() =>
                        void handleOpenExternalPay(
                          activeOrder.requiresHostedWeb || !activeOrder.payUrl
                            ? JIMU_PURCHASE_URL
                            : activeOrder.payUrl,
                        )
                      }
                      className="mt-1 gap-1.5"
                    >
                      <ExternalLink className="h-3.5 w-3.5" />
                      重新打开支付页
                    </Button>
                  </div>
                )}

                <div className="mt-3 text-[20px] font-bold tabular-nums text-fg-1">
                  {formatPaymentCurrency(payDisplayAmount, orderCurrency)}
                </div>
                <div className="mt-1 flex items-center gap-2 text-[12px] text-fg-3">
                  <span>订单号 #{activeOrder.orderId}</span>
                  <span>·</span>
                  <span>有效期 {formatCountdown(remainingSeconds)}</span>
                </div>

                {isOrderQrMode && activeOrder.payUrl && (
                  <Button
                    type="button"
                    variant="link"
                    size="sm"
                    onClick={() => void handleOpenExternalPay(activeOrder.payUrl!)}
                    className="mt-1 h-auto p-0 text-[12.5px]"
                  >
                    在浏览器打开支付页
                  </Button>
                )}
              </div>

              {payingHint && (
                <p className="m-0 rounded-[10px] border border-amber-200 bg-amber-50 px-3 py-2 text-[12.5px] text-amber-900 dark:border-amber-800 dark:bg-amber-950 dark:text-amber-100">
                  {payingHint}
                </p>
              )}
            </div>

            <DialogFooter className="border-t border-border/70">
              <Button
                type="button"
                variant="outline"
                disabled={isCancelling}
                onClick={() => void handleCancelOrder()}
              >
                {isCancelling ? "取消中..." : "取消订单"}
              </Button>
              <Button
                type="button"
                disabled={isVerifying}
                onClick={() => void handleManualVerify()}
                className="gap-1.5 bg-inverse text-inverse-fg hover:bg-inverse-hover"
              >
                {isVerifying && (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                )}
                我已完成支付
              </Button>
            </DialogFooter>
          </>
        )}

        {viewState === "paid" && (
          <>
            <div className="flex-auto min-h-0 overflow-y-auto px-6 py-4">
              <div className="flex flex-col items-center rounded-[14px] border border-emerald-200 bg-success-soft px-5 py-6 text-center dark:border-emerald-800">
                <CheckCircle2 className="h-10 w-10 text-success-text" />
                <div className="mt-2.5 text-[16px] font-semibold text-success-text">
                  充值已到账
                </div>
                <p className="m-0 mt-1 text-[13px] text-fg-2">
                  实付{" "}
                  {formatPaymentCurrency(
                    paidStatus?.payAmount ??
                      paidStatus?.amount ??
                      payDisplayAmount,
                    paidStatus?.currency || orderCurrency,
                  )}
                  {paidStatus?.bonusAmount && paidStatus.bonusAmount > 0
                    ? ` · 额外赠送 $${paidStatus.bonusAmount.toFixed(2)}`
                    : ""}
                </p>
              </div>
            </div>
            <DialogFooter className="border-t border-border/70">
              <Button
                type="button"
                onClick={() => handleOpenChange(false)}
                className="bg-inverse text-inverse-fg hover:bg-inverse-hover"
              >
                完成
              </Button>
            </DialogFooter>
          </>
        )}

        {viewState === "failed" && (
          <>
            <div className="flex-auto min-h-0 overflow-y-auto px-6 py-4">
              <div className="flex items-start gap-2.5 rounded-[12px] border border-border bg-subtle p-4 text-[13px] text-fg-2">
                <AlertCircle className="mt-0.5 h-4 w-4 shrink-0 text-danger-text" />
                <span>{failedReason || "支付未完成，请重新发起充值。"}</span>
              </div>
            </div>
            <DialogFooter className="border-t border-border/70">
              <Button
                type="button"
                variant="outline"
                onClick={() => handleOpenChange(false)}
              >
                关闭
              </Button>
              <Button
                type="button"
                onClick={() => resetDialogState()}
                className="bg-inverse text-inverse-fg hover:bg-inverse-hover"
              >
                重新充值
              </Button>
            </DialogFooter>
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}
