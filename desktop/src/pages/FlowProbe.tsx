import { lazy, Suspense } from "react";
import { useTranslation } from "react-i18next";
import { useSearchParams } from "react-router-dom";
import { ArrowRightLeft, Database } from "lucide-react";
import "./FlowProbe.css";

const FlowProbeSources = lazy(() => import("./FlowProbeSources"));
const FlowProbeRelay = lazy(() => import("./FlowProbeRelay"));

type ProbeTab = "sources" | "relay";

/** 接入: upstream credentials and local relay in one page (two tabs). */
export default function FlowProbe() {
    const { t } = useTranslation();
    const [params, setParams] = useSearchParams();
    const tab: ProbeTab = params.get("tab") === "relay" ? "relay" : "sources";

    const select = (next: ProbeTab) => {
        setParams(next === "sources" ? {} : { tab: next }, { replace: true });
    };

    return (
        <div className="flowprobe-tabs-page">
            <div className="flowprobe-tab-row flowprobe-tabs-page__tabs" role="tablist">
                <button
                    role="tab"
                    aria-selected={tab === "sources"}
                    className={`flowprobe-chip ${tab === "sources" ? "is-active" : ""}`}
                    onClick={() => select("sources")}
                >
                    <Database size={14} />
                    {t("flowprobe.tab_sources")}
                </button>
                <button
                    role="tab"
                    aria-selected={tab === "relay"}
                    className={`flowprobe-chip ${tab === "relay" ? "is-active" : ""}`}
                    onClick={() => select("relay")}
                >
                    <ArrowRightLeft size={14} />
                    {t("flowprobe.tab_relay")}
                </button>
            </div>
            <Suspense fallback={null}>
                {tab === "sources" ? <FlowProbeSources /> : <FlowProbeRelay />}
            </Suspense>
        </div>
    );
}
